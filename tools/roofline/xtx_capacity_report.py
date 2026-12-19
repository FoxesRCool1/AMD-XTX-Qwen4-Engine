"""Recheck measured XTX capacity steps from private logs. No GPU access."""

import argparse
import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kv_capture import probe
from kv_report import digest
from xtx_guard import HOST_KEEP, MIB, RESERVE, require
from xtx_profile import DEPTHS, active_prefill


def read(d):
    def load(name):
        return json.loads((d / (name + ".json")).read_text())

    def rows(name):
        with (d / (name + ".jsonl")).open() as f:
            yield from map(json.loads, f)

    m = load("manifest")
    n = m["tokens"]
    pages = int(m["env"]["PF_KV_SWEEP_PAGES"])
    ctx = 786432 if n < 786432 else 1048576
    require(
        n in DEPTHS
        and pages in (256, 280)
        and m["action"] == "capacity"
        and m["env"]["PF_KV_SWEEP"] == "bounded"
        and m["env"]["KV_SLOTS"] == "2048",
        "wrong profile",
    )
    require(
        not (d / "failure.json").exists()
        and not (d / "kernel.log").read_text().strip(),
        "invalid attempt",
    )
    done = load("success")
    spec = load("models")["data"][0]["meta"]["engine"]
    require(
        spec["ctx"] == spec["seq_ctx"] == ctx
        and spec["kv_hot"] == 65536
        and spec["spec_depth"] == 2
        and spec["mtp_active"]
        and spec["trained_context"] == 1048576
        and spec["prefill_batch_tokens"] == 8192
        and spec["prefill_chunk_tokens"] == 2048,
        "worker contract",
    )
    answers = list(rows("capacity"))
    names = ["overflow", "cold", "handoff", "append"]
    if n == 1000000:
        names += ["rejected", "rejected", "limit"]
    require(
        [r["case"] for r in answers] == names + ["disconnect", "resume"],
        "incomplete case list",
    )
    cold, hand, append = answers[1:4]
    cut, resumed = answers[-2:]
    require(
        answers[0]["error"]["code"] == 400
        and 0 < cut["partial"] < n
        and cut["cancel_ms"] > 0,
        "no overflow or cancellation",
    )
    if n == 1000000:
        require(
            [r["tokens"] for r in answers[4:7]] == [ctx, ctx + 1, ctx - 1]
            and all(r["error"]["code"] == 400 for r in answers[4:6])
            and answers[6]["usage"]["completion_tokens"] == 1,
            "boundary check missing",
        )
    for row in (cold, append, resumed):
        t = row["timings"]
        require(
            row["stop"] == "stop"
            and row["answer"].strip()
            and row["visible_ttft_ns"] > 0
            and t["cache_n"] <= t["prefix_n"] <= row["common"],
            "invalid result",
        )
        probe.check_counts(row, row["tokens"], bool(t["cache_n"]), row["common"])
    require(
        cold["tokens"] == resumed["tokens"] == n
        and cold["common"] == 0
        and append["tokens"] > n
        and append["timings"]["cache_n"] > 0
        and resumed["common"] <= cut["partial"] + 1
        and cold["ids"] == resumed["ids"]
        and cold["answer"] == resumed["answer"],
        "input, cache or replay mismatch",
    )
    tokens = list(rows("tokens"))
    require(
        tokens[0]["ids"] == tokens[-1]["ids"]
        and not tokens[-2]["ids"]
        and len(tokens[0]["ids"]) == cold["usage"]["completion_tokens"],
        "generated IDs changed",
    )
    log = (d / "server.log").read_text()
    require(
        "released all tracked buffers" in log and "sweep unavailable" not in log,
        "worker shutdown or route",
    )
    require(
        next(rows("rounds"))["pos"] == hand["decode_at"] == n - 1,
        "decode position mismatch",
    )
    batches = re.findall(
        rf"^bounded batch start=(\d+) n=(\d+) total={n - 1}$", log, re.MULTILINE
    )
    pos = 0
    for start, size in batches:
        require(
            int(start) == pos and int(size) == min(8192, n - 1 - pos), "prefill gap"
        )
        pos += int(size)
        if pos == n - 1:
            break
    require(
        pos == hand["prefill"] == n - 1 and hand["sweep"] == min(pages * 2048, n - 1),
        "prefill mismatch",
    )
    if pos > pages * 2048:
        require(
            f"sweep tiered start={pages * 2048} total={pos} pages={pages}" in log,
            "no transition",
        )
    usage = list(rows("usage"))
    free = m["vram_bytes"] - max(int(r["mem_info_vram_used"]) for r in usage)
    available = min(r["available"] for r in usage)
    require(
        free >= RESERVE
        and available >= HOST_KEEP
        and all(
            r["pci"] == m["pci"]
            and r["power_dpm_force_performance_level"] == "auto"
            and r["resets"] == usage[0]["resets"]
            and not r["swap"]
            for r in usage
        ),
        "hardware alert",
    )
    return {
        "id": d.name,
        "build": m["hashes"][m["command"][0]],
        "device": m["pci"],
        "host_layers": spec["host_expert_layers"],
        "xtx_prefill": active_prefill(spec, m["env"]),
        "tokens": n,
        "ctx": ctx,
        "pages": pages,
        "handoff": hand,
        "input": cold["ids"],
        "generated": digest(tokens[0]["ids"]),
        "correct": cold["correct"],
        "scores": cold["scores"],
        "ttft_s": cold["visible_ttft_ns"] / 1e9,
        "append_ms": append["visible_ttft_ns"] / 1e6,
        "append_cache": append["timings"]["cache_n"],
        "cancel_ms": cut["cancel_ms"],
        "resume_cache": resumed["timings"]["cache_n"],
        "resume_s": resumed["visible_ttft_ns"] / 1e9,
        "free_mib": free / MIB,
        "available_mib": available / MIB,
        "swap_out_mib": done["swap_bytes"] / MIB,
    }


def review(paths):
    data = [read(d) for d in paths]
    require(
        len(
            {
                (r["build"], r["device"], r["host_layers"], r["xtx_prefill"])
                for r in data
            }
        )
        == 1,
        "mixed builds, devices or profiles",
    )
    require(
        len({(r["tokens"], r["pages"]) for r in data}) == len(data),
        "duplicate successful step",
    )
    for n in DEPTHS:
        group = [r for r in data if r["tokens"] == n]
        require(
            len({(r["input"], r["generated"]) for r in group}) <= 1,
            "pool-dependent output",
        )
    return sorted(data, key=lambda r: (r["tokens"], r["pages"]))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("paths", type=Path, nargs="+")
    p.add_argument("--strict", action="store_true")
    args = p.parse_args()
    result = review(args.paths)
    if args.strict:
        require(
            {(r["tokens"], r["pages"]) for r in result}
            == {(n, 280) for n in DEPTHS} | {(655360, 256), (1000000, 256)},
            "missing steps",
        )
    print(json.dumps(result, indent=2, allow_nan=False))
