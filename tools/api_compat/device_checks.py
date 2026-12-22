"""Checks for the real worker, independent of scripted timings and token counts."""

import itertools

from wire import require


def stable(response):
    out = {k: response[k] for k in ("text", "thinking", "reason", "sequence", "usage")}
    out["calls"] = [call[1:] for call in response["calls"]]
    out["details"] = {
        k: v
        for k, v in response["crimson"].items()
        if k not in ("timings", "request_id")
    }
    return out


def check(response, name, req, rid, capacity, is_chat, thinking):
    limit = req["max_tokens"]
    d = response["crimson"]
    require(d["request_id"] == rid, name, "correlation")
    ctx = d["context"]
    cached = d["cache"]["cached_tokens"]
    require(ctx["capacity"] == capacity and ctx["effective_max_tokens"] == limit, ctx)
    require(
        ctx["prompt_tokens"] == cached + d["cache"]["fresh_tokens"], ctx, d["cache"]
    )
    usage = response["usage"]
    if is_chat:
        require(
            usage["prompt_tokens_details"]["cached_tokens"] == cached
            and usage["prompt_tokens"] == ctx["prompt_tokens"]
            and usage["completion_tokens_details"]["reasoning_tokens"]
            == d["reasoning_tokens"],
            usage,
        )
        require(
            usage["total_tokens"]
            == usage["prompt_tokens"] + usage["completion_tokens"],
            usage,
        )
    else:
        require(
            usage["cache_read_input_tokens"] == cached
            and usage["input_tokens"] == d["cache"]["fresh_tokens"],
            usage,
        )
    if not req["cache_prompt"]:
        require(cached == 0, "uncached request", cached)
    if thinking:
        require(response["thinking"] and d["reasoning_tokens"] > 0, "missing thinking")
    else:
        require(
            not response["thinking"] and not d["reasoning_tokens"],
            "unexpected thinking",
        )
    progress = response["progress"]
    require(
        all(0 <= p["cache"] <= p["processed"] <= p["total"] for p in progress),
        progress,
    )
    require(
        all(i["processed"] <= j["processed"] for i, j in itertools.pairwise(progress)),
        progress,
    )
    print(
        name,
        response["reason"],
        "cached",
        cached,
        "thinking",
        d["reasoning_tokens"],
        flush=True,
    )
    return response
