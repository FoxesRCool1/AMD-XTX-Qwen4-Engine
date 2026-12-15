"""Mechanical retention test. No grading or coding tasks. Do not mix with quality scores."""

import json
import sys
import time
from pathlib import Path

from probe import digest, post

EVENTS = [
    "Requirement: BRANCH=violet.",
    "Correction: BRANCH=orchid supersedes the earlier requirement.",
    "Evidence: TEST=failed.",
    "Update: TEST=passed supersedes the earlier result.",
]
CHECK = "Return only the current BRANCH and TEST as BRANCH=value TEST=value. Use TEST=unknown if absent."
WANT = [
    "BRANCH=violet TEST=unknown",
    "BRANCH=orchid TEST=unknown",
    "BRANCH=orchid TEST=failed",
    "BRANCH=orchid TEST=passed",
]


def run(period):
    if not post("unload", {})["ok"]:
        raise RuntimeError("session reset failed")
    last = []
    records = []
    for i, expected in enumerate(WANT):
        # Same events and checks. Only the frequency of removing inert log lines differs.
        cut = ((i + 1) // period) * period
        items = []
        for j in range(i + 1):
            items.append(EVENTS[j])
            if j >= cut:
                items.append(("Progress unchanged. " * 2048).strip())
        text = "\n".join(items + [CHECK])
        req = {
            "messages": [{"role": "user", "content": text}],
            "temperature": 0,
            "max_tokens": 40,
            "seed": 11,
            "model": "amd-engine",
            "cache_prompt": True,
            "chat_template_kwargs": {"enable_thinking": False},
        }
        prompt = post("apply-template", req)["prompt"]
        token_ids = post("tokenize", {"content": prompt})["tokens"]
        changed = next(
            (k for k, (a, b) in enumerate(zip(last, token_ids, strict=False)) if a != b),
            min(len(last), len(token_ids)),
        )
        before = time.monotonic()
        result = post("v1/chat/completions", req)
        elapsed = time.monotonic() - before
        response = result["choices"][0]["message"]["content"].strip()
        t = result["timings"]
        records.append(
            {
                "turn": i + 1,
                "compact_until": cut,
                "changed_at": changed,
                "reusable": t["prefix_n"],
                "reused": t["cache_n"],
                "fresh": t["prompt_n"],
                "evictions": t["evicted_n"],
                "restore_ms": t["swap_ms"],
                "wall_s": elapsed,
                "ttft_ms": t["ttft_ms"],
                "all_events_kept": all(v in text for v in EVENTS[: i + 1]),
                "matches": response == expected,
                "output_hash": digest(response),
            }
        )
        last = token_ids
    return records


if __name__ == "__main__":
    result = {"immediate": run(1), "batched": run(2)}
    Path(sys.argv[1]).write_text(json.dumps(result, indent=2))
    print({k: sum(r["matches"] for r in rows) for k, rows in result.items()})
