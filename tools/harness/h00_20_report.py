"""Recheck the MA05 local probe, independent of the full H20 acceptance matrix."""

import json
import sys
from collections import Counter
from pathlib import Path
from statistics import median

LENGTHS = (4096, 32768, 131072)


def rows(root, name):
    data = [
        json.loads(line) for line in (root / f"{name}.jsonl").read_text().splitlines()
    ]
    assert data and all(r["status"] == "PASS" for r in data), name
    return data


def calibrated(root, file, case):
    (record,) = (r for r in rows(root, file) if r["case"] == case)
    profile = record["performance"]["id"]
    samples = record["measurements"]
    assert sorted(Counter(s["context"] for s in samples).values()) == [2, 2, 2]
    for s in samples:
        assert s["profile"] == profile and s["synthetic"] and s["parallel"] == 1
        assert s["ttft_ms"] >= 0 and 0 < s["generated"] <= 64
        assert s["context"] + s["generated"] <= s["window"]
        assert s["visible_tps"] > 0 and s["decode_tps"] > 0
        print(
            f"| {file} | {s['context']} | {s['cached']} | {s['ttft_ms']} | "
            f"{s['prefill_tps']:.1f} | {s['visible_tps']:.2f} | {s['decode_tps']:.2f} |"
        )
    return profile


def index(root, file, arms):
    data = rows(root, file)
    table = {(r["prompt"], r["seed"], r["case"]): r for r in data}
    assert len(table) == len(data) and len({r["build"] for r in data}) == 1
    assert set(table) == {(n, i, a) for n in LENGTHS for i in range(1, 6) for a in arms}
    for r in data:
        assert not r["errors"] and r["count"] == 512
        assert r["before"]["policy"] == r["after"]["policy"] == "high"
        assert r["vram_samples"] > 0
    return table


def paired(base, solo, side):
    profile = base["profile"]
    assert base["build"] != solo["build"] and base["arm"] == "base"
    assert solo["arm"] == side["arm"] == "dynamic"
    assert profile == solo["profile"] == side["profile"]
    assert profile["kv_hot"] == 106496 and profile["prefill_chunk_tokens"] == 1024
    assert profile["kv"] == "q8_0" and profile["spec_depth"] == 2
    assert profile["seq_ctx"] == 262144 and profile["seqs"] == 1
    assert base["content_sha256"] == solo["content_sha256"] == side["content_sha256"]
    assert not base["side"] and not solo["side"]
    s, r = side["side"], side["resource"]
    b = s["branch"]
    assert s["observed"] >= side["target"] == 64 and s["count"] == 200
    assert b["main_end"] > b["main_start"] and b["pages"] > 0
    assert b["device_after"] == r["device"]["bytes"]
    assert b["device_high"] - b["device_after"] == b["private_bytes"]
    assert 0 < b["private_bytes"] <= r["side_peak_bytes"]
    assert 0 <= side["prompt"] - b["fork"] <= 2048
    assert s["visible_ms"] > 0
    if side["prompt"] == 131072:
        assert s["visible_ms"] < 1000
    return (
        base["elapsed_ms"],
        solo["elapsed_ms"],
        side["elapsed_ms"],
        side["elapsed_ms"] - solo["elapsed_ms"],
        s["visible_ms"],
        side["max_pause_ms"],
        (side["vram_peak"] - solo["vram_peak"]) / 2**20,
        b["private_bytes"] / 2**20,
        side["prompt"] - b["fork"],
        s["observed"],
    )


def main(root):
    print("# Step 20 local measurements\n")
    cases = rows(root, "cases")
    assert sorted(r["case"] for r in cases) == ["M17", "M18", "M19", "M20", "MA05"]
    for row in cases:
        print(f"- {row['case']} PASS, {row['reason']}")
    print("\n## Isolated calibration\n")
    print(
        "Native 35B on the XTX and Qwen3.8-27B via local CPU HTTP. Rows in execution order. "
        "The first native request includes loading. TTFT measures visible client output.\n"
    )
    print(
        "| Run | Input | Cached | TTFT ms | Prefill tok/s | Visible tok/s | Decode tok/s |"
    )
    print("|---|---:|---:|---:|---:|---:|---:|")
    native = calibrated(root, "native", "native-calibration")
    cpu = calibrated(root, "27b", "messages-calibration")
    assert native != cpu
    print("\n## 35B warm HTTP probe\n")
    print(
        "Five seeds per length after one warm-up. Median / nearest-rank p95 (maximum for n = 5). "
        "Times in ms. Extra time and VRAM are paired differences against dynamic solo. "
        "All 512-token main hashes match within each triple. Every branch produced 200 tokens "
        "and returned to the resident device allocation.\n"
    )
    print(
        "| Input | Prior solo | Dynamic solo | With side | Extra | Side TTFT | Main gap | "
        "Extra VRAM MiB | Private MiB | Replayed | Trigger |"
    )
    print("|---:" * 11 + "|")
    base = index(root, "reference", ["solo"])
    dynamic = index(root, "adaptive", ["solo", "side"])
    for n in LENGTHS:
        values = [
            paired(base[n, i, "solo"], dynamic[n, i, "solo"], dynamic[n, i, "side"])
            for i in range(1, 6)
        ]
        cells = [f"{median(col):.1f} / {max(col):.1f}" for col in zip(*values)]
        print(f"| {n} | " + " | ".join(cells) + " |")
    print(
        "\nLocal diagnostic only. The prior binary ran separately at matching chunk size. "
        "These short deterministic requests do not establish throughput gains or H20 acceptance."
    )


if __name__ == "__main__":
    main(Path(sys.argv[1]))
