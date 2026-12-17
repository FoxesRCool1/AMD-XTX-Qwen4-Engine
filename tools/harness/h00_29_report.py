"""Recompute step 29 from retained records. Reject incomplete runs and threshold misses."""

import hashlib
import json
import sys
from itertools import product
from pathlib import Path

import h20_matrix
from h00_29_measure import BUILDS, SIZES
from h00_29_stats import dist, h19_cells, index, quality, reference, warm
from h00_29_tasks import NAMES, external, freeze
from h20_cost_report import report as cost

DATA = Path("bench/results/H00-20261216/step29")


def load(name):
    p = DATA / (name + ".jsonl")
    return [json.loads(v) for v in p.read_text().splitlines()] if p.exists() else []


def pack(values):
    return " / ".join("–" if v is None else str(round(v, 3)) for v in values)


def pins(rows):
    index(
        rows,
        ("size", "stage", "trigger"),
        product(SIZES, range(6), [f"PROBE-{i:02}" for i in range(20)]),
    )
    for row in rows:
        stage = row["stage"]
        if (
            row["fixture"]
            or row["seed"] != 11
            or (stage and row["reduction"][0] <= row["reduction"][1])
        ):
            raise ValueError("unverified reduction or simulated probe")
    return [
        r
        for r in rows
        if not r["visible"] or not r["raw_exact"] or r.get("cli_rejected")
    ]


def build_match(rows):
    builds = {
        "candidate": (
            BUILDS["C"],
            "3c68b81a55af782e867a372268b7ddc98b531942",
            "dynamic",
        ),
        "base": (
            "17aa5fad50d20f7a6481ad370ce32f2c7ae19decae20c5a86e1804a58167c7f3",
            "15c0d391a9b435392158a506a1ce4b0e16d8370f",
            "single",
        ),
    }
    return bool(rows) and all(
        r["backend"] == "XTX"
        and r["model"] == "Qwen4-35B-A3B UD-IQ4_XS"
        and (r["cli_sha256"], r["revision"], r["scheduler"]) == builds[r["arm"]]
        for r in rows
    )


def side(rows):
    summary = h20_matrix.score(rows)
    summary["missing_count"] = len(summary.pop("missing"))
    summary["violations"] = [
        r["run"]
        for r in rows
        if r.get("error")
        or (
            r["size"] == 131072
            and r["op"] == "btw"
            and (r.get("ttft_ms") or 1000) >= 1000
        )
    ]
    summary["build_match"] = build_match(rows)
    summary["prefix_failures"] = [
        r["run"]
        for r in rows
        if r["arm"] == "candidate"
        and r["op"] in ("btw", "automatic")
        and (
            r.get("next_main_cached") is None
            or r["size"] - r["next_main_cached"] > 2048
        )
    ]
    return summary


def edits(rows):
    cases = ["patch-" + name for name in NAMES]
    table = index(rows, ("case", "arm"), product(cases, "ABC"))
    mismatches = []
    for case in cases:
        for field in ("task", "expected", "result", "tools", "prompts"):
            if any(table[case, arm][field] != table[case, "A"][field] for arm in "BC"):
                mismatches.append([case, field])
    for r in rows:
        if r["build"] != BUILDS[r["arm"]] or r["seed"] != 11:
            raise ValueError("unmatched CLI")
    return {
        "mismatches": mismatches,
        "failures": [
            [r["case"], r["arm"]]
            for r in rows
            if r["status"] != "PASS" or r["result"] != r["expected"] or r["errors"]
        ],
        "wall_ms": [dist([table[c, arm]["wall_ms"] for c in cases]) for arm in "ABC"],
    }


def generate():
    lines = ["# Step 29 · Local acceptance", ""]
    data = {}
    issues = []

    def assess(label, fn):
        try:
            data[label] = fn()
        except (ValueError, TypeError, KeyError, IndexError, OSError) as exc:
            issues.append(f"{label} OPEN ({exc})")
            return False
        return True

    if assess("h19", lambda: list(h19_cells(load("h19")))):
        lines += [
            "## H19",
            "",
            "A / B / C. Five warm checks each. Times are milliseconds. The final three columns cover C only.",
            "",
            "| Input | Files | Median | p95 = max | Outside % | Writes / new | Largest clock gap % | Parity | Bytes above 2× | Binding bytes | Journal bytes |",
            "|---:|---:|---|---|---|---|---:|---|---:|---:|---:|",
        ]
        for r in data["h19"]:
            errors = r["parity_errors"]
            lines.append(
                f"| {r['size']} | {r['files']} | {pack(x[0] for x in r['turn_ms'])} | {pack(x[1] for x in r['turn_ms'])} | {pack(r['non_model_pct'])} | {pack(r['ratio'])} | {r['max_gap']} | {', '.join(errors) or 'PASS'} | {r['excess']} | {r['binding']} | {r['journal']} |"
            )
        if any(
            r["parity_errors"] or r["failures"].get("C") or r["max_gap"] > 2
            for r in data["h19"]
        ):
            issues.append("H19 FAIL. See per-arm failures in summary.json.")
    hot = load("hot")
    if assess("hot", lambda: list(warm(hot))):
        lines += [
            "",
            "## XTX · paired latency",
            "",
            "30 pairs after five warm-ups. Median / p95 / max in ms. Change is the median paired percentage with 95% bootstrap limits. Negative values favor the second arm.",
            "",
            "| Input | Pair | Clock | First | Second | Paired Δ | Change % | <1% |",
            "|---:|---|---|---|---|---|---|",
        ]
        for r in data["hot"]:
            lines.append(
                f"| {r['size']} | {r['pair']} | {r['metric']} | {pack(r['baseline'])} | {pack(r['candidate'])} | {pack(r['delta_ms'])} | {pack(r['change_pct'])} | {r['status']} |"
            )
        lines += [
            "",
            "Cold prefix on a resident worker, A / B / C / legacy, one measurement each in ms.",
            "",
        ]
        for n in SIZES:
            cold = {r["arm"]: r for r in hot if r["size"] == n and r["case"] == "cold"}
            lines.append(
                f"- {n} · {pack(cold[k]['wall_ms'] for k in ['A', 'B', 'C', 'legacy'])}"
            )
        if any(r["invalid"] for r in data["hot"]):
            issues.append("Hot path FAIL. Cache, clock or parity violation.")
        if any(r["status"] != "PASS" for r in data["hot"] if r["metric"] != "wall_ms"):
            issues.append("Hot path not cleared for all pairs at 1%.")
    if assess(
        "long",
        lambda: reference(
            load("long128k"),
            load("../card-a/run1-endpoint-deep"),
            json.loads((DATA.parent / "step18/identity.json").read_text())["table"],
        ),
    ):
        ref = data["long"]
        lines += [
            "",
            "## Long reference",
            "",
            "Archived A and new C, 127998 cold tokens. Median / p95 / max decode tok/s.",
            f"A {pack(ref['tps'][0])}. C {pack(ref['tps'][1])}. Mismatched seeds {ref['mismatch'] or 'none'}.",
        ]
        if ref["mismatch"]:
            issues.append("Long reference FAIL")
    if assess("edits", lambda: edits(load("edits"))):
        edit = data["edits"]
        lines += [
            "",
            "## Isolated edits",
            "",
            "12 tasks per build. Each requires one read and one patch. Check the stored bytes and the unchanged project.",
            f"Failures {len(edit['failures'])}/36. Differing fields {len(edit['mismatches'])}. Median ms A / B / C {pack(x[0] for x in edit['wall_ms'])}.",
        ]
        if edit["mismatches"] or edit["failures"]:
            issues.append("Isolated edit mismatch")
    if assess("quality", lambda: list(quality(load("C"), load("D")))):
        lines += [
            "",
            "## Real models · text responses",
            "",
            "Success counts and median times in ms for C / D. The last column uses the intersection of solved tasks. Rates compare D minus C in percentage points with paired 95% bootstrap limits.",
            "",
            "| Group | n | Solved | Only C / D | Difference pp | All attempts | Common solutions |",
            "|---|---:|---|---|---|---|---|",
        ]
        for r in data["quality"]:
            lines.append(
                f"| {r['group']} | {r['n']} | {pack(r['solved'])} | {r['only_c']} / {r['only_d']} | {pack(r['difference_pp'])} | {pack(x[0] for x in r['all_ms'])} | {pack(x[0] if x else None for x in r['both_ms'])} |"
            )
        controls = load("controls")
        if (
            controls != [dict(t.record(), status="PASS") for t in external()]
            or (DATA / "tasks.jsonl").read_text() != freeze()
        ):
            issues.append("Missing independent grader controls")
        replay = load("replay")
        missing = {
            r["case"]
            for r in load("C")
            if r["status"] == "FAIL" and r["group"] != "HumanEval"
        }
        if (
            len(replay) != len(missing)
            or {r["case"] for r in replay} != missing
            or any(
                r["status"] != "PASS"
                or not r["reproduced"]
                or not r["decoder_match"]
                or r["tool_calls"]
                or r["seed"] != 11
                or r["build"] != BUILDS["C"]
                for r in replay
            )
        ):
            issues.append("Decoder replay incomplete or mismatch")
        if replay:
            lines += [
                "",
                f"C misses reproduced {sum(r['reproduced'] for r in replay)}/{len(replay)}. Raw replay input-count rejections {sum(r['raw_input_mismatch'] for r in replay)}. Matches after omitting the live prompt count {sum(r['decoder_match'] for r in replay)}. No original score was changed.",
                "",
            ]
        for arm in "CD":
            rows = load(arm)
            lines.append(
                f"- {arm} · {sum(bool(r['source_exact']) for r in rows)}/12 exact citation suffixes, {sum(r['repeat'] for r in rows)} repeated requests, {sum(r['tool_calls'] for r in rows)} tool calls, {sum(r['tool_errors'] for r in rows)} tool errors."
            )
    lines += ["", "## H20", ""]
    if assess("pin_misses", lambda: pins(load("pins"))):
        lines.append(
            f"Pins {360 - len(data['pin_misses'])}/360 exact with 20 probes per stage."
        )
        if data["pin_misses"]:
            issues.append("Pin fidelity FAIL")
    if assess("matrix", lambda: side(load("base") + load("probe") + load("side"))):
        m = data["matrix"]
        lines += [
            "",
            f"Matrix {m['received']}/{m['expected']}. Missing {m['missing_count']}. Issues {len(m['issues'])}. See summary.json for individual IDs.",
            "",
            "| Cell | Attempts | Errors | Times recorded | p50 / p95 / p99 / max ms |",
            "|---|---:|---:|---:|---|",
        ]
        for name, c in sorted(m["cells"].items()):
            lines.append(
                f"| {name} | {c['attempts']} | {c['errors']} | {c['visible']} | {pack(c['ttft_ms'].values()) or '–'} |"
            )
        if not m["passed"] or not m["build_match"] or m["prefix_failures"]:
            issues.append("H20 matrix OPEN or failed")
    rows = load("decode")
    manifest = [
        r
        for r in h20_matrix.schedule()
        if r["arm"] == "candidate"
        and r["size"] == 131072
        and r["load"] == "decode"
        and r["op"] == "btw"
    ]
    repeat = h20_matrix.score(rows, manifest)
    data["decode_repeat"] = repeat
    repeat["build_match"] = build_match(rows)
    if not repeat["passed"] or not repeat["build_match"]:
        issues.append("Separate decode repeat incomplete or failed")
    for cell in repeat["cells"].values():
        done = sum(bool(r.get("side_done")) for r in rows if not r["warmup"])
        lines += [
            "",
            f"Independent decode repeat. {cell['visible']}/{cell['attempts']} visible, {done} Side completions, {cell['errors']} failed trials. p50 / p95 / p99 / max ms {pack(cell['ttft_ms'].values())}. Excluded from the matrix.",
        ]
    if assess("cost", lambda: cost(load("cost"))):
        for r in data["cost"]["pairs"]:
            lines += [
                "",
                f"Main +{r['added_ms']:.2f} ms with 200 Side tokens. Requested {r['target']}, observed {r['observed']}. First Side text {r['side_visible_ms']:.2f} ms. Peak delta {r['peak_delta_mib']:.2f} MiB.",
            ]
        pairs = data["cost"]["pairs"]
        expected = {
            (arm, t)
            for arm in ("dynamic", "one", "two")
            for t in (1, 255, 256, 257, 512)
        }
        for key, reason in data["cost"]["issues"]:
            lines.append(f"- {key} · {reason}")
        if (
            data["cost"]["issues"]
            or {(r["key"].split("/")[0], r["target"]) for r in pairs} != expected
        ):
            issues.append("H20 cost targets failed or paired controls missing")
    switch = load("switch")
    if (
        len(switch) != 1
        or switch[0]["fixture"]
        or switch[0]["status"] != "PASS"
        or switch[0]["cli"] != BUILDS["C"]
        or switch[0]["open_effects"]
        or switch[0]["applied"] != 1
        or switch[0]["checks"] != 1
        or not {"switch", "compact", "return"}.issubset(
            {op["operation"] for op in switch[0]["operations"]}
        )
    ):
        issues.append("Real model switch OPEN")
    else:
        lines += ["", "## Switch and compaction", ""]
        for op in switch[0]["operations"]:
            lines.append(f"- {op['operation']} {op['wall_ms']:.1f} ms")
    for mode in (
        "hot",
        "quality",
        "cpu",
        "switch",
        "pins",
        "base",
        "probe",
        "side",
        "cost",
        "long",
        "replay",
        "decode",
    ):
        manifest = DATA / f"{mode}-build.json"
        if not manifest.exists():
            issues.append(f"{mode} build record OPEN")
            continue
        meta = json.loads(manifest.read_text())
        if not meta["files"] or any(
            not (DATA / name).is_file()
            or hashlib.sha256((DATA / name).read_bytes()).hexdigest() != sha
            for name, sha in meta["files"].items()
        ):
            issues.append(f"{mode} raw measurement file changed")
    data["issues"] = issues
    lines += ["", "## Decision", "", *["- " + s for s in issues]]
    (DATA / "summary.json").write_text(
        json.dumps(data, indent=2, allow_nan=False) + "\n"
    )
    (DATA / "results.md").write_text("\n".join(lines) + "\n")
    return issues


if __name__ == "__main__":
    failed = generate()
    print("\n".join(failed))
    sys.exit(int(bool(failed)))
