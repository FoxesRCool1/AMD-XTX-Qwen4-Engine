"""Measure template identity and sampled endpoint behaviour without saving messages."""

import hashlib
import json
import sys
import urllib.request
from pathlib import Path


def post(route, data):
    with urllib.request.urlopen(
        "http://127.0.0.1:18971/" + route, json.dumps(data).encode(), timeout=120
    ) as r:
        return json.load(r)


def digest(obj):
    return hashlib.sha256(json.dumps(obj, sort_keys=True).encode()).hexdigest()


def probe(out):
    rows = []
    for mode in ("default", "off", "low", "high", "xhigh", "zero"):
        req = {
            "model": "amd-engine",
            "messages": [{"role": "user", "content": "Compute 307 + 405."}],
            "seed": 11,
            "max_tokens": 128,
            "cache_prompt": False,
        }
        if mode == "off":
            req["chat_template_kwargs"] = {"enable_thinking": False}
        elif mode == "zero":
            req["thinking_budget_tokens"] = 0
        elif mode != "default":
            req["reasoning_effort"] = mode
        prompt = post("apply-template", req)["prompt"]
        ids = post("tokenize", {"content": prompt})["tokens"]
        resp = post("v1/chat/completions", req)
        rows.append(
            {
                "mode": mode,
                "ids": digest(ids),
                "tokens": len(ids),
                "usage": resp["usage"],
                "output": digest(resp["choices"]),
                "finish": resp["choices"][0]["finish_reason"],
                "thinking": bool(resp["choices"][0]["message"].get("reasoning_content")),
            }
        )
    (out / "probe.json").write_text(json.dumps(rows, indent=2))
    if len({r["ids"] for r in rows[1:5]}) != 4:
        raise ValueError("effort templates collapsed")


if __name__ == "__main__":
    probe(Path(sys.argv[1]))
