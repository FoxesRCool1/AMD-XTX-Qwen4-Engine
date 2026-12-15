"""Measure overlapping cached decodes and evictions in a dedicated two-slot server."""

import json
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Barrier

from probe import digest, post


def chat(key, n, gate=None):
    req = {
        "model": "amd-engine",
        "temperature": 0,
        "seed": 11,
        "max_tokens": n,
        "messages": [
            {
                "role": "user",
                "content": (" " + key) * 4200
                + "\nList the first 400 prime numbers in order and explain the process.",
            }
        ],
        "cache_prompt": True,
    }
    if gate:
        gate.wait(5)
    before = time.monotonic()
    r = post("v1/chat/completions", req)
    timing = r["timings"]
    return {
        "key": key,
        "elapsed": time.monotonic() - before,
        "digest": digest(r["choices"]),
        **{
            k: timing[k]
            for k in (
                "pair_rounds",
                "prompt_n",
                "cache_n",
                "queue_ms",
                "ttft_ms",
                "seq",
                "evicted_n",
                "swap_ms",
                "predicted_n",
            )
        },
    }


def measure(out):
    keys = ["blue", "green"]
    records = [chat(k, 512) for k in keys]
    with ThreadPoolExecutor(2) as pool:
        gate = Barrier(2)
        jobs = [pool.submit(chat, k, 512, gate) for k in keys]
        records.extend(job.result() for job in jobs)
    # Force pressure on the bounded conversation shelf, without exhausting physical VRAM.
    for name in ("red", "black", "yellow", "purple", "orange", "white"):
        records.append(chat(name, 4))
    records.extend(chat(k, 512) for k in keys)
    out.write_text(json.dumps(records, indent=2))
    if not any(r["pair_rounds"] for r in records[2:4]) or not sum(r["evicted_n"] for r in records):
        raise ValueError("no overlapping decode or eviction observed")
    if any(len({r["digest"] for r in records if r["key"] == k}) != 1 for k in keys):
        raise ValueError("changed greedy output")


if __name__ == "__main__":
    measure(Path(sys.argv[1]))
