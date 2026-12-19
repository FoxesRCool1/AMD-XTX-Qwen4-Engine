"""Reconcile endpoint controls and serial sweep profiles with the selected arm."""

import argparse
import csv
import json
import sys
from collections import Counter
from pathlib import Path
from statistics import median

sys.path.insert(0, str(Path(__file__).resolve().parent))
import kv_report
from kv_ledger import KINDS, POSITIONS, write_ledger
from kv_metrics import target
from kv_trace import read_trace, require


def table(path, rows):
    require(rows, f"empty table {path.name}")
    with path.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def category(phase):
    if phase.startswith("moe_"):
        return "MoE"
    if phase.startswith("gdn_"):
        return "GDN"
    if phase in ("score", "topk", "union"):
        return "index"
    if phase.startswith("attn_") or phase in ("pair", "independent", "causal"):
        return "attention"
    if phase in KINDS or phase in ("index_move", "ring_fill"):
        return "KV"
    return "other"


def bands(batches, copies):
    require(len(batches) == len(copies) == 62, "incomplete depth")
    totals = KINDS + ("history_h2d_regions", "append_d2h_regions")
    for count in (1, 2):
        for i in range(0, len(batches), count):
            chunk = batches[i : i + count]
            start, end = chunk[0]["start"], chunk[-1]["end"]
            sec = sum(b["host_s"] for b in chunk)
            yield dict(
                view="batch" if count == 1 else "band",
                start=start,
                end=end,
                positions=end - start,
                h_first=chunk[0]["h"],
                h_last=chunk[-1]["h"],
                **{k: sum(c[k] for c in copies[i : i + count]) for k in totals},
                host_s=sec,
                positions_s=(end - start) / sec,
                **{
                    k: sum(b[k] for b in chunk)
                    for k in (
                        "gpu_ns",
                        "queries",
                        "record_s",
                        "submit_s",
                        "wait_s",
                        "stamps_s",
                    )
                },
            )


def phases(batches, finish):
    for b in batches:
        require(sum(b["phase"].values()) == b["gpu_ns"], "missing GPU phase")
        for name, ns in sorted(b["phase"].items()):
            yield {
                "start": b["start"],
                "end": b["end"],
                "category": category(name),
                "phase": name,
                "gpu_ns": ns,
                "dispatches": b["dispatches"][name],
                "barriers": b["barriers"][name],
            }
    for key, phase in (("index", "index_move"), ("ring", "ring_fill")):
        yield {
            "start": POSITIONS,
            "end": POSITIONS,
            "category": "KV",
            "phase": phase,
            "gpu_ns": finish[key][1],
            "dispatches": 0,
            "barriers": None,
        }


def band(values, group, start, end):
    if group == "unattributed":
        return None
    return sum(
        v["gpu_ns"]
        for v in values
        if v["category"] == group and start <= v["start"] < end
    )


def breakdown(rows, wall):
    sums = Counter()
    for r in rows:
        sums[r["category"]] += r["gpu_ns"]
    sums["unattributed"] = wall - sum(sums.values())
    require(sums["unattributed"] >= 0, "GPU intervals exceed wall")
    return sums


def inspect(path, baseline, pairs):
    meta = json.loads((path / "manifest.json").read_text())
    mode = meta["mode"]
    require(mode in ("control", "depth", "groups", "detail"), "unexpected profile mode")
    require(
        all(baseline[k] == v for k, v in meta.items() if k != "mode"),
        "changed identity",
    )
    run = kv_report.read(path, mode=mode)
    require(
        kv_report.digest((baseline["plan"], meta)) == run["fixed_config"],
        "different plan",
    )
    w, pages = run["work"], run["effective"]
    control = [r for r in pairs if r["work"] == w and int(r["effective"]) == pages]
    for k in (
        "input_fingerprint",
        "input_sha",
        "answer_sha",
        "rounds_sha",
        "tokens_sha",
    ):
        require({r[k] for r in control} == {run[k]}, f"parity mismatch {k}")
    center = median(int(r["ns"]) for r in control)
    delta = run["ns"] / center - 1
    key = {"run": path.name, "mode": mode, "work": w, "pages": pages}
    values = {
        k: run[k]
        for k in (
            "ns",
            "prefill_ns",
            "handoff_ns",
            "checkpoint_ms",
            "model_ms",
            "r1_ms",
            "min_free_mib",
            "min_ram_mib",
            "server_sha",
        )
    }
    info = dict(
        **key,
        **values,
        baseline_ns=center,
        change_pct=delta * 100,
        warning=abs(delta) > 0.03,
        gpu_ns=None,
        finish_gpu_ns=None,
        unattributed_ns=None,
    )
    server = (path / "server.log").read_text()
    if mode == "control":
        require(
            "kv_submit " not in server and "pf_trace " not in server,
            "markers on control",
        )
        return info, None
    data = read_trace(server, POSITIONS, pages, mode)
    batches, _, finish, _ = data
    info["gpu_ns"] = sum(b["gpu_ns"] for b in batches)
    info["finish_gpu_ns"] = sum(t for _, t in finish.values())
    info["unattributed_ns"] = run["ns"] - info["gpu_ns"] - info["finish_gpu_ns"]
    require(
        info["unattributed_ns"] >= 0 and info["finish_gpu_ns"] <= run["handoff_ns"],
        "time coverage",
    )
    return info, data


def reduce_profiles(paths, root, out, *, partial=False):
    baseline = json.loads((root / "selected-baseline.json").read_text())
    require(
        baseline["decision"] == "PASS" and baseline["effective_pages"] == 280,
        "no 280 baseline",
    )
    with (root / "pairs.csv").open() as f:
        pairs = list(csv.DictReader(f))
    require(len(paths) == len(set(paths)), "duplicate profile")
    runs, depth, groups, ranking = [], [], [], []
    captures = {}
    seen = set()
    for path in paths:
        info, data = inspect(path, baseline, pairs)
        runs.append(info)
        mode = info["mode"]
        seen.add((info["work"], mode, info["pages"]))
        if data is None:
            continue
        batches, copies, finish, _ = data
        pages = info["pages"]
        require(captures.setdefault(pages, copies) == copies, "copy drift")
        key = {k: info[k] for k in ("run", "mode", "work", "pages")}
        depth.extend({**key, **row} for row in bands(batches, copies))
        if mode == "groups":
            values = list(phases(batches, finish))
            groups.extend({**key, **row} for row in values)
            sums = breakdown(values, info["ns"])
            for name, t in sums.most_common():
                early = band(values, name, 0, 16384)
                late = band(values, name, 475136, 491520)
                bounds = target(
                    info["ns"], info["prefill_ns"], t if early is not None else 0
                )
                ranking.append(
                    dict(
                        **key,
                        category=name,
                        ns=t,
                        first_16384_ns=early,
                        late_16384_ns=late,
                        change_ns=late - early if early is not None else None,
                        last_full_ns=band(values, name, 491520, 499712),
                        tail_ns=band(values, name, 499712, 499999),
                        hypothetical_2x_ns=info["ns"] - t / 2
                        if early is not None
                        else None,
                        **bounds,
                    )
                )
    require(len({r["server_sha"] for r in runs}) == 1, "mixed profiler binary")
    if not partial:
        require(
            all(
                (w, m, 280) in seen
                for w in ("rf", "code")
                for m in ("control", "depth", "groups", "detail")
            )
            and 440 in captures,
            "incomplete campaign",
        )
    out.mkdir(exist_ok=True, parents=True)
    table(out / "profiles.csv", runs)
    if depth:
        table(out / "depth.csv", depth)
        write_ledger(out / "sweep-ledger.csv", captures)
    if groups:
        table(out / "groups.csv", groups)
        table(out / "ranking.csv", ranking)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--partial", action="store_true")
    parser.add_argument("paths", type=Path, nargs="+")
    args = parser.parse_args()
    reduce_profiles(args.paths, args.baseline, args.out, partial=args.partial)
