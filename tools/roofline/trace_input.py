"""Read the loopback capture and the matching server's pf_trace lines."""

import json
import math
import re
from collections import Counter, defaultdict

from work import pad, seconds

TAGS = {
    "chunk": (),
    "rf_gather": (),
    "stage": ("layer",),
    "dc3": ("layer",),
    "rf": (),
    "rf_phase": ("phase",),
    "rf_moe": ("layer",),
    "rf_op": ("i",),
}
TEXT = {
    "format",
    "name",
    "phase",
    "shader",
    "role",
    "spec",
    "local",
    "grid",
    "mnk",
    "wave",
    "form",
    "mode",
    "mask",
    "calls",
    "counts",
    "real_counts",
    "area",
    "stage_area",
    "stage_claims",
    "queue",
}
RAW_NS = ("gpu_ns", "stamp_us", "period_ns", "upload_us")
CONFIG = (
    "run_id",
    "device",
    "sha",
    "mode",
    "ctx",
    "hot",
    "batch",
    "stage",
    "chunk",
    "prompt_tokens",
)
VARIANT = (
    "shader_id",
    "name",
    "role",
    "spec",
    "grid",
    "local",
    "wave",
    "mnk",
    "format",
    "family",
    "form",
    "depth",
    "tokens",
    "pad",
    "round_cols",
    "memory",
    "planes",
)


def require(ok, message):
    if not ok:
        raise ValueError(message)


ROUND_INCLUDES_QUERIES = "0f5d9d36a860a4d23610519708a8cd30883d9a63"


def round_metadata(sha, span):
    """Preserve the emitted value even on the build that included Q and IQ."""
    raw = span.get("round_bytes")
    correction = 0
    if sha == ROUND_INCLUDES_QUERIES:
        # layout.rs attn_s reuses one range for scores and partials. The
        # original marker measured s.sel - s.score instead of s.q - s.score.
        expected = max(34_873_344, 64 * span["ctx"])
        correction = span["chunk"] * (4096 + 512) * 4
        require(raw == expected + correction, "unexpected round scratch layout")
    if raw is None:
        return {}
    return {
        "raw_round_bytes": raw,
        "raw_round_bytes_source": "pf_trace.rf.round_bytes",
        "round_bytes": raw - correction,
        "round_bytes_source": "derived" if correction else "raw",
        "round_bytes_excluded_q_iq": correction,
    }


def verify_manifest(m):
    require(
        m["schema"] == 1 and not m.get("fixture"),
        "unsupported manifest schema or fixture",
    )
    seen = set()
    for r in m["runs"]:
        rid = r["run_id"]
        require(rid not in seen, "duplicate run ID")
        require(re.fullmatch(r"[a-zA-Z0-9._-]+", rid), "invalid run ID")
        seen.add(rid)
        require(
            not r.get("fixture")
            and not rid.lower().startswith("fixture")
            and r["device"].lower() != "synthetic",
            "fixtures are test inputs only",
        )
        require(
            r["device"] == m["device"] and r["sha"] == m["sha"],
            "use separate manifests for different devices and builds",
        )
        require(r.get("phase", "prefill") == "prefill", "unsupported execution phase")
        require(0 < r["prompt_tokens"] <= r["ctx"], "token range")
        require(
            r["batch"] == r["chunk"], "batched traces need absolute subchunk positions"
        )


def endpoint(path, run):
    c = json.loads(path.read_text())
    t, u = c["timings"], c["usage"]
    n = run["prompt_tokens"]
    require(c.get("run_id", run["run_id"]) == run["run_id"], "wrong capture ID")
    require(
        c.get("kind", "cold") == "cold" and not c.get("fixture"),
        "cold request required",
    )
    require(c["tokens"] == t["prompt_n"] == u["prompt_tokens"] == n, "prompt mismatch")
    require(
        t["cache_n"] == u.get("prompt_tokens_details", {}).get("cached_tokens", 0) == 0,
        "cache hit in cold request",
    )
    e = c.get("engine", {})
    for field, key in (
        ("ctx", "ctx"),
        ("kv_hot", "hot"),
        ("prefill_chunk_tokens", "chunk"),
        ("prefill_batch_tokens", "batch"),
        ("spec_depth", "spec"),
    ):
        if field in e:
            require(e[field] == run[key], "engine mismatch " + field)
    for field, key in (("prompt_sha256", "ids"), ("output_sha256", "answer_sha256")):
        require(run.get(field, c[key]) == c[key], "capture mismatch " + key)
    out = {
        "prompt_sha256": c["ids"],
        "output_sha256": c["answer_sha256"],
        "cached": t["cache_n"],
        "correct": c.get("correct"),
        "visible_ttft_ms": c["visible_ttft_ms"],
        "elapsed_ms": c["elapsed_ms"],
        "completion_tokens": u["completion_tokens"],
    }
    out.update(
        {
            k: t[k]
            for k in (
                "ttft_ms",
                "prompt_ms",
                "predicted_ms",
                "queue_ms",
                "load_ms",
                "ckpt_ms",
                "flip_ms",
                "tier_ms",
                "total_ms",
            )
            if k in t
        }
    )
    for key, value in out.items():
        if key.endswith("_ms"):
            seconds(value, "ms")
    require(out["prompt_ms"] > 0, "missing prefill time")
    out["prompt_tps"] = n * 1000 / out["prompt_ms"]
    return out


def parse(path):
    events = defaultdict(lambda: {tag: {} for tag in TAGS})
    with path.open() as f:
        for line in f:
            if not line.startswith("pf_trace "):
                continue
            tag = line.split(None, 2)[1]
            if tag not in TAGS:
                continue
            row = {}
            for k, s in re.findall(r"(\w+)=(\S+)", line):
                require(k not in row, "duplicate field " + k)
                row[k] = (
                    s
                    if k in TEXT
                    else (int(s) if re.fullmatch(r"-?\d+", s) else float(s))
                )
                if isinstance(row[k], float):
                    require(math.isfinite(row[k]), "non-finite marker")
                if (
                    k in RAW_NS
                    or k.endswith("_us")
                    or k in ("wall", "rec", "submit", "wait")
                ):
                    require(row[k] >= 0, "negative duration " + k)
            tags = events[row["pos"]][tag]
            key = tuple(row[k] for k in TAGS[tag])
            require(key not in tags, f"duplicate {tag} at {row['pos']} {key}")
            tags[key] = row
    return events


def validate(events, run, manifest):
    expected = 0
    timed = 0
    for pos, items in sorted(events.items()):
        c = items["chunk"].get(())
        require(
            c
            and pos == expected
            and 0 < c["n"] <= run["chunk"]
            and c["pad"] == pad(c["n"]),
            f"chunk sequence {pos}",
        )
        expected += c["n"]
        require(c["end"] > c["t"], "negative or zero host interval")
        gather = items["rf_gather"].get(())
        if gather:
            require(
                gather["end"] >= gather["t"] and gather["bytes"] == c["n"] * 2048 * 4,
                "invalid PLE gather",
            )
        for table in items.values():
            for e in table.values():
                require(e.get("n", c["n"]) == c["n"], "wrong chunk length")
        for v in items["stage"].values():
            require(
                v["validated"] == 1
                and v["staged"] == min(v["unique"], v["slots"])
                and v["overflow"] == (v["unique"] - v["staged"] if v["slots"] else 0)
                and v["stage_bytes"] == 4352 * v["staged"]
                and v["fallback_bytes"] == 1088 * v["fallback_cells"]
                and v["logical_h2d_bytes"] == v["fallback_bytes"] + v["stage_bytes"],
                "invalid DC3 stage accounting",
            )
        rf = items["rf"].get(())
        if run["mode"] in ("span", "detail"):
            require(
                set(items["stage"]) == {(i,) for i in range(3, 40, 4)},
                "incomplete stage trace",
            )
        if run["mode"] == "span":
            require(rf, "missing GPU span")
        if not rf:
            require(
                not (items["rf_phase"] or items["rf_op"] or items["rf_moe"]),
                "orphan GPU markers",
            )
            continue
        timed += 1
        require(
            rf["mode"] == run["mode"]
            and rf["pad"] == c["pad"]
            and items["rf_phase"]
            and rf["gpu_ns"] > 0,
            "mismatched GPU span",
        )
        require(
            1 <= rf["bits"] <= 64
            and rf["period_ns"] > 0
            and 1 < rf["queries"] <= 8192
            and rf["available"] == 1
            and rf["mask"] == "ALL_COMMANDS",
            "invalid GPU timestamp configuration",
        )
        require(
            c["wall"] * 1e6 < 2 ** rf["bits"] * rf["period_ns"],
            "host interval allows timestamp wrap",
        )
        for field, key in (
            ("timestamp_period_ns", "period_ns"),
            ("timestamp_valid_bits", "bits"),
        ):
            if manifest.get(field) is not None:
                require(rf[key] == manifest[field], "timestamp mismatch " + field)
        for field in ("format", "ctx", "hot", "chunk"):
            require(rf[field] == run[field], "unexpected RF " + field)
        phases = items["rf_phase"]
        for field in ("gpu_ns", "dispatches", "barriers"):
            require(
                sum(v[field] for v in phases.values()) == rf[field],
                "inconsistent phase sum " + field,
            )
        require(
            sum(v["ranges"] for v in phases.values()) + 1 == rf["queries"],
            "inconsistent query count",
        )
        if run["mode"] == "detail":
            require(
                set(items["rf_moe"]) == {(i,) for i in range(40)},
                "incomplete routing histograms",
            )
            sums = defaultdict(Counter)
            for op in items["rf_op"].values():
                acc = sums[op["phase"]]
                acc["ranges"] += 1
                for field in ("gpu_ns", "dispatches", "barriers"):
                    acc[field] += op[field]
            for (name,), phase in phases.items():
                require(
                    all(
                        sums[name][k] == phase[k]
                        for k in ("gpu_ns", "dispatches", "barriers", "ranges")
                    ),
                    "inconsistent dispatch group " + name,
                )
            ids = sorted(key[0] for key in items["rf_op"])
            require(
                ids and ids == list(range(rf["queries"] - 1)),
                "incomplete dispatch sequence",
            )
        else:
            require(not items["rf_op"], "unexpected dispatch detail")
    if run["mode"] in ("trace", "span", "detail", "dc3"):
        require(
            events and expected == run["prompt_tokens"] - 1, "incomplete cold trace"
        )
    else:
        require(not events, "unexpected tracing on endpoint run")
    if run["mode"] in ("span", "detail"):
        require(timed, "missing GPU times")
