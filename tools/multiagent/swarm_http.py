"""Loopback, text-only measurement helpers. Never log a body or an SSE event."""

import hashlib
import itertools
import json
import math
import time

from client import check, validate


def digest(obj):
    return hashlib.sha256(json.dumps(obj, sort_keys=True).encode()).hexdigest()


def lcp(*seqs):
    return next(
        (i for i, row in enumerate(zip(*seqs)) if len(set(row)) > 1),
        min(map(len, seqs)),
    )


def fits(ids, output, ctx, reserve=0):
    left = ctx - len(ids) - output - reserve
    if not ids or output < 1 or left < 0:
        raise ValueError(f"insufficient rendered headroom ({left})")
    return left


def post(c, route, body):
    with c.open(route, body) as r:
        check(r.status == 200, route, r.status)
        return json.load(r)


def render(c, body):
    text = post(c, "/apply-template", body)["prompt"]
    ids = post(c, "/tokenize", {"content": text, "parse_special": True})["tokens"]
    fits(ids, body["max_tokens"], c.meta["seq_ctx"])
    return ids


def p95(items):
    return sorted(items)[math.ceil(0.95 * len(items)) - 1] if items else None


def stream(c, body, ids):
    """SSE coalesces tokens. Clock payload arrivals, excluding role and keepalives."""
    start = time.monotonic()
    arrivals, content, reasoning = [], [], []
    visible = timings = usage = None
    finished = False
    with c.open(
        "/v1/chat/completions",
        dict(body, stream=True, stream_options={"include_usage": True}),
    ) as r:
        check(r.status == 200, r.status)
        for line in r:
            if not line.startswith(b"data:"):
                continue
            data = line[5:].strip()
            if data == b"[DONE]":
                finished = True
                break
            now = (time.monotonic() - start) * 1000
            d = json.loads(data)
            check("error" not in d, "SSE error")
            if "timings" in d:
                timings = d["timings"]
            if d.get("usage"):
                usage = d["usage"]
            for choice in d.get("choices", []):
                delta = choice.get("delta", {})
                check(not delta.get("tool_calls"), "unexpected tool generation")
                text = delta.get("content") or ""
                thought = delta.get("reasoning_content") or ""
                if text or thought:
                    arrivals.append(now)
                    content.append(text)
                    reasoning.append(thought)
                if visible is None and text.strip():
                    visible = now
    check(finished and timings and usage, "incomplete stream")
    validate(timings, c.meta)
    check(
        usage["prompt_tokens"] == len(ids) == timings["cache_n"] + timings["prompt_n"],
        "template mismatch",
    )
    check(
        0 < timings["predicted_n"] == usage["completion_tokens"] <= body["max_tokens"],
        "unexpected generation length",
    )
    message = {
        "role": "assistant",
        "content": "".join(content),
        "reasoning_content": "".join(reasoning),
    }
    return message, {
        "timings": timings,
        "input_sha256": digest(ids),
        "rendered_n": len(ids),
        "headroom": fits(ids, body["max_tokens"], c.meta["seq_ctx"]),
        "first_payload_ms": arrivals[0] if arrivals else None,
        "first_visible_ms": visible,
        "p95_delta_gap_ms": p95([b - a for a, b in itertools.pairwise(arrivals)]),
        "response_sha256": digest(message),
        "wall_ms": (time.monotonic() - start) * 1000,
    }
