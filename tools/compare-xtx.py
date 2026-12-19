#!/usr/bin/env python3
"""Compare two complete cold-prompt bench-endpoint runs on the same GPU setup."""

import argparse
import hashlib
import re
import json
import math
from pathlib import Path
from statistics import median

METRICS = ("tok_s", "prompt_tps", "ttft_ms")
SHARDS = [
    "9ac1d6d207656af457571f7acd06896f0af1a71c40cd14ea1c99d2c1d2bd1832",
    "419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4",
]


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def read(path, power="high", digest=None, *, with_mmproj=False, warm=False):
    data = path.read_bytes()
    if digest is not None:
        require(hashlib.sha256(data).hexdigest() == digest, f"changed run {path.name}")
    env, *rows, end = [json.loads(line) for line in data.splitlines()]
    require(
        env["type"] == "env"
        and end["type"] == "end"
        and end.get("summary")
        and end["rows"] == len(rows),
        "run incomplete",
    )
    run = env["run"]
    require(
        run["runner"] == "bench-endpoint"
        and run["warmup"]
        and not run["two_turn"]
        and run["sampling"]["cache_prompt"] is warm,
        "need bench-endpoint with warm-up and the requested cache mode",
    )
    require(
        {"copy", "long", "reason"} <= set(run["prompts"])
        and len(set(run["seeds"])) >= 5,
        "need copy, long, reason and at least five seeds",
    )
    require(
        [s["sha256"] for s in env["model"]["shards"]] == SHARDS,
        "expected the updated UD-IQ4_XS shards",
    )
    workloads = [(w["name"], w["sha256"]) for w in run["workloads"]]
    require(
        [name for name, _ in workloads] == run["prompts"]
        and all(digest for _, digest in workloads),
        "missing workload hashes",
    )
    meta = run["server"]["entry"]["meta"]
    config = dict(meta["engine"])
    # Only the original two verified shards are comparable to the stock runs.
    if "ngram" in config:
        table = config.pop("ngram")
        require(
            table["source"] == "bundled"
            and table["format"] == "IQ4_NL"
            and table["bytes"] == 11520258048
            and table["row_bytes"] == 72
            and table["offset"] == 192
            and table["mapped_bytes"] == 11520258240
            and table.get("primary_sha256", SHARDS[0]) == SHARDS[0]
            and table.get("file_sha256", SHARDS[1]) == SHARDS[1],
            "expected the bundled UD-IQ4_XS n-gram table",
        )
    # Older benchmark servers used these presets for the verified shards.
    # Keep every reported override in the comparison signature.
    config.setdefault("profile", "Qwen4-35B-A3B UD-IQ4_XS")
    config.setdefault("sampling", {
        "thinking": dict(temperature=1.0, top_p=0.95, top_k=20, presence_penalty=0.0),
        "plain": dict(temperature=0.7, top_p=0.8, top_k=20, presence_penalty=1.5),
        "plain_forced_call": dict(temperature=0.7, top_p=0.8, top_k=20, presence_penalty=0.0),
    })
    for key in ("binary", "binary_mtime"):
        config.pop(key, None)
    # The binary revision is the comparison variable. Keep the engine
    # version, model, tokenizer, RoPE, template, hardware and driver checks.
    if "identity" in config and "backend" in config["identity"]:
        ident = dict(config["identity"])
        ident["backend"] = re.sub(r" \((?:[0-9a-f]{12}|unknown)\)$", "", ident["backend"])
        config["identity"] = ident
    if "resources" in config:
        # Live free memory includes other applications. Compare held pools.
        from copy import deepcopy
        config["resources"] = deepcopy(config["resources"])
        for key in ("vram_used", "device_free", "ram_available"):
            config["resources"].pop(key, None)
    if "resources" in config and "device_keep" in config["resources"]:
        config.setdefault("device_keep_bytes", config["resources"]["device_keep"])
    if "prefill_chunk_tokens" in config:
        config.setdefault("prefill_batch_tokens", config["prefill_chunk_tokens"])
    # Older servers did not report these single-sequence defaults.
    require(
        config.pop("host_expert_layers", 0) == 0
        and config.pop("seqs", 1) == 1
        and config.pop("ctx", meta["n_ctx"]) == meta["n_ctx"]
        and config.pop("seq_ctx", meta["n_ctx"]) == meta["n_ctx"]
        and not config.get("round_log"),
        "need single-sequence text runs with all experts on the GPU and no round log",
    )
    # Text-only endpoint metadata has used null, false or an absent projector field.
    projector = config.get("mmproj")
    require(
        projector is True if with_mmproj else not projector,
        "projector setting differs from the requested comparison (--with-mmproj)",
    )
    if meta["n_ctx"] <= 131072 and config.get("kv_hot") == meta["n_ctx"]:
        del config["kv_hot"]
    config.setdefault("no_tools_note", False)
    config.setdefault("reasoning_budget", None)
    # Before --image-strict-max, vision used the soft limit. Text runs report null.
    config.setdefault("image_strict_max", False if projector else None)
    # The first R9700 server used these fixed limits before they became options.
    config.setdefault("park", 3)
    config.setdefault("park_budget_bytes", 4 << 30)
    # Before host-cache accounting, the budget was unlimited. Single-sequence
    # tiered KV has two planes in each of ten attention layers plus the draft.
    config.setdefault("host_cache_budget_bytes", None)
    if not config.get("kv_hot") or config["kv_hot"] >= meta["n_ctx"]:
        if meta["n_ctx"] <= 131072 or config.get("kv_hot") == meta["n_ctx"]:
            config.setdefault("resident_host_kv_bytes", 0)
    elif config.get("kv") in ("q8_0", "f16"):
        cell = 544 if config["kv"] == "q8_0" else 1024
        config.setdefault("resident_host_kv_bytes", 2 * 11 * meta["n_ctx"] * cell)
    signature = {
        "system": {k: v for k, v in env["system"].items() if k != "host"},
        "workloads": workloads,
        "context": meta["n_ctx"],
        "engine": config,
        "sampling": run["sampling"],
        "max_tokens": run["n"],
        "warmup": run["warmup"],
        "seeds": run["seeds"],
    }
    expected = [(p, seed) for p in run["prompts"] for seed in run["seeds"]]
    require(
        [(r["prompt"], r["seed"]) for r in rows] == expected
        and len(set(expected)) == len(expected),
        "missing, reordered or duplicate rows",
    )
    if warm:
        counts = dict(zip(run["prompts"], run["expected_prompt_tokens"], strict=True))
    for row in rows:
        cached = 0
        if warm:
            total = counts[row["prompt"]]
            if row["seed"] != run["seeds"][0]:
                cached = total - 1
            require(total > 1 and row["prompt_n"] == total - cached, "unexpected warm prompt length")
        require(
            row["type"] == "row"
            and row["cache_n"] == cached
            and row["gpu"]["power_level"] == power
            and row["text_hash"],
            f"need expected cache counts, {power} power level and output hashes",
        )
        if with_mmproj:
            require(row["timings"]["image_n"] == 0, "need text-only requests")
        require(
            all(math.isfinite(row[m]) and row[m] > 0 for m in METRICS),
            "missing or invalid timing",
        )
    return signature, rows


def matched(left, a, right, b):
    for key in left:
        require(left[key] == right[key], f"{key} differs between runs")
    for r, s in zip(a, b, strict=True):
        for key in ("text_hash", "prompt_n", "predicted_n", "finish_reason"):
            require(
                r[key] == s[key], f"{r['prompt']} seed {r['seed']} differs in {key}"
            )


def cloud_runs(path):
    snapshot = json.loads(path.read_text(encoding="utf-8"))
    require(snapshot["format"] in ("xtx-cloud-v1", "gpu-cloud-v1"), "unknown cloud snapshot")
    runs = snapshot["runs"]
    require(isinstance(runs, dict) and len(runs) >= 2, "need repeated cloud runs")
    results = []
    for name, digest in runs.items():
        require(Path(name).name == name and name.endswith(".jsonl"), "bad run name")
        require(isinstance(digest, str) and len(digest) == 64, "missing run digest")
        current = read(path.parent / name, "auto", digest)
        if results:
            matched(*results[0], *current)
        results.append(current)
    return results


def batch_signature(signature):
    """Allow only the experiment's scratch delta, keeping all other pools fixed."""
    config = signature["engine"]
    chunk = config["prefill_chunk_tokens"]
    batch = config.pop("prefill_batch_tokens", chunk)
    require(chunk in (1024, 2048) and batch in (chunk, 4096, 8192),
            "unknown effective chunk or batch")
    memory = config["resources"]
    scratch = config.pop("prefill_scratch_bytes")
    require(scratch == memory["pools"]["device"]["prefill scratch"],
            "reported prefill scratch disagrees with allocator")
    for heap, pool in [("device", "prefill scratch"), ("bar", "prefill step + PLE")]:
        size = memory["pools"][heap].pop(pool)
        for key in ["bytes", "peak"]:
            memory[heap][key] -= size
    return batch


def compare(before, after, *, cloud=False, with_mmproj=False, expert_batch=False):
    require(not (cloud and with_mmproj), "projector comparisons require pinned clocks")
    refs = cloud_runs(before) if cloud else [read(before, with_mmproj=with_mmproj)]
    left, a = refs[0]
    right, b = read(after, "auto" if cloud else "high", with_mmproj=with_mmproj)
    if expert_batch:
        require(not cloud and not with_mmproj, "local text runs only")
        old, new = batch_signature(left), batch_signature(right)
        require(old != new, "both runs used the same effective expert batch")
        print(f"Expert batch {old} -> {new}")
    matched(left, a, right, b)
    if cloud:
        print("Cloud only. Brackets show the range of baseline run medians.")
    loss = False
    for name, _ in left["workloads"]:
        for metric in METRICS:
            samples = [
                [r[metric] for r in rows if r["prompt"] == name] for _, rows in refs
            ]
            x = median(value for sample in samples for value in sample)
            y = median(r[metric] for r in b if r["prompt"] == name)
            slower = y > x if metric == "ttft_ms" else y < x
            loss |= slower
            note = "RECHECK" if slower else ""
            if cloud:
                medians = [median(sample) for sample in samples]
                low, high = min(medians), max(medians)
                direction = (
                    "WITHIN" if low <= y <= high else "SLOWER" if slower else "FASTER"
                )
                note = f"[{low:.3f}, {high:.3f}] {direction}"
            print(
                f"{name:16} {metric:12} {x:10.3f} -> {y:10.3f}  "
                f"{(y / x - 1) * 100:+7.3f}% {note}"
            )
    # Cloud timing is descriptive. Only pinned runs can trigger the release gate.
    return 0 if cloud else int(loss)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--with-mmproj",
        action="store_true",
        help="require both local servers to have a vision projector loaded for text requests",
    )
    mode.add_argument("--expert-batch", action="store_true",
                      help="compare two effective batch sizes, accounting for scratch bytes")
    mode.add_argument(
        "--cloud",
        action="store_true",
        help="use a repeated auto-clock snapshot for a diagnostic comparison only",
    )
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    try:
        raise SystemExit(
            compare(
                args.baseline,
                args.candidate,
                cloud=args.cloud,
                expert_batch=args.expert_batch,
                with_mmproj=args.with_mmproj,
            )
        )
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as err:
        parser.error(f"Cannot compare runs ({err})")
