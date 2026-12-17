"""Verify endpoint provenance and keep output changes separate from timing."""

import math
import runpy
from pathlib import Path
from statistics import median

import cohort_speed as speed
import gate
import quality as q

XTX = runpy.run_path(str(Path(__file__).resolve().parents[1] / "compare-xtx.py"))
METRICS = ("tok_s", "ttft_ms")
FAULT = {"spec_depth": 0, "shortlist": 0, "margins": None}


def read(path):
    sig, rows = XTX["read"](path)
    if (
        sig["context"] != 131072
        or sig["engine"]["kv"] != "q8_0"
        or sig["seeds"] != list(range(1, 6))
        or sig["max_tokens"] != 512
        or sig["sampling"]
        != {"temperature": 1, "top_p": 0.95, "top_k": 20, "cache_prompt": False}
        or [k for k, _ in sig["workloads"]] != list(speed.PROMPTS)
        or any(r["prompt_n"] != speed.PROMPTS[r["prompt"]] for r in rows)
    ):
        raise ValueError("unexpected cold workload")
    return sig, rows


def parity(reference, other, fault=False):
    sig, rows = reference
    actual, trials = other
    expected = dict(sig, engine={**sig["engine"], **FAULT}) if fault else sig
    if actual != expected:
        raise ValueError("changed system, workload, or server configuration")
    changed = []
    for a, b in zip(rows, trials, strict=True):
        keys = ["text_hash", "predicted_n", "finish_reason"]
        if not fault:
            keys += ["draft_n", "draft_n_accepted", "draft_n_short_miss"]
        diff = [k for k in keys if a[k] != b[k]]
        if not fault and a["timings"]["rounds"] != b["timings"]["rounds"]:
            diff.append("rounds")
        if diff:
            changed.append([a["prompt"], a["seed"], diff])
    if changed and not fault:
        raise ValueError(f"unmatched output or work: {changed}")
    return changed


def values(run, prompt, metric):
    return [r[metric] for r in run[1] if r["prompt"] == prompt]


def calibrate(runs):
    for other in runs[1:]:
        parity(runs[0], other)
    return {
        p: {m: gate.noise([values(run, p, m) for run in runs]) for m in METRICS}
        for p in speed.PROMPTS
    }


def score(a, b, bands, fault=False):
    changed = parity(a, b, fault)
    stats = {
        p: {
            m: gate.timing(
                values(a, p, m), values(b, p, m), bands[p][m], m == "ttft_ms"
            )
            for m in METRICS
        }
        for p in speed.PROMPTS
    }
    return {
        "changed_outputs": changed,
        "metrics": stats,
        "flag": any(row["flag"] for group in stats.values() for row in group.values()),
    }


def distinct(paths):
    hashes = [q.checksum(p) for p in paths]
    if len(set(hashes)) != len(hashes):
        raise ValueError("reused observations")


def compare(before, after, calibration):
    distinct([before, after, *calibration])
    runs = list(map(read, calibration))
    a, b = read(before), read(after)
    parity(runs[0], a)
    bands = calibrate(runs)
    return {"band_log": bands, **score(a, b, bands)}


def summary(run):
    result = {}
    for p in speed.PROMPTS:
        group = [r for r in run[1] if r["prompt"] == p]
        drafts = sum(r["draft_n"] for r in group)
        result[p] = {
            "acceptance": round(sum(r["draft_n_accepted"] for r in group) / drafts, 5)
            if drafts
            else None,
            **{
                m: [round(f(values(run, p, m)), 4) for f in (min, median, max)]
                for m in METRICS
            },
        }
    return result


def report(root, out):
    spec = speed.plan(root)
    if q.load(out / "plan.json") != spec or {
        d.name for d in out.iterdir() if d.is_dir()
    } != {name for name, _ in speed.schedule()}:
        raise ValueError("changed speed plan or coverage")
    files, runs = {}, {}
    for name, fault in speed.schedule():
        path = out / name
        hashes = [s.split()[0] for s in (path / "build").read_text().splitlines()]
        expected = [
            spec["sha256"][k]
            for k in ("spec0.sh" if fault else "server", "bench-endpoint")
        ]
        files[name] = q.checksum(path / "cold.jsonl")
        if (
            hashes != expected
            or (path / "diagnostic.log").read_bytes()
            or files[name] != q.load(path / "checksum.json")
        ):
            raise ValueError("unexpected build, diagnostics or changed timing file")
        runs[name] = read(path / "cold.jsonl")
        engine = runs[name][0]["engine"]
        if engine["prefill_chunk_tokens"] != spec["prefill_chunk"] or engine[
            "spec_depth"
        ] != (0 if fault else 2):
            raise ValueError("changed chunk or depth")
    if len(set(files.values())) != len(files):
        raise ValueError("reused observations")
    calibration = [runs[f"cal-{i}"] for i in range(1, 5)]
    bands = calibrate(calibration)
    checks = []
    for i in range(1, 6):
        a = runs[f"{i}-a"]
        parity(calibration[0], a)
        checks.append(
            {
                "aa": score(a, runs[f"{i}-b"], bands),
                "ab": score(a, runs[f"{i}-fault"], bands, True),
            }
        )
    passed = sum(not c["aa"]["flag"] for c in checks)
    flagged = sum(c["ab"]["flag"] for c in checks)
    return {
        "aa_passes": passed,
        "ab_flags": flagged,
        "flag": passed != 5 or flagged != 5,
        "plan": spec,
        "files": files,
        "checks": checks,
        "per_run": {name: summary(run) for name, run in runs.items()},
        "adverse_threshold_pct": {
            p: {
                m: round(100 * math.expm1(b if m == "ttft_ms" else -b), 5)
                for m, b in group.items()
            }
            for p, group in bands.items()
        },
    }
