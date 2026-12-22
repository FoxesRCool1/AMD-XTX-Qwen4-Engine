"""Protocol matrix. Freeze requests, generator scripts and oracles before serving."""

import itertools
import json

AXES = {
    "api": ("chat", "messages"),
    "wire": ("json", "sse"),
    "thinking": ("off", "on", "budget"),
    "tools": ("none", "one", "many", "error_result"),
    "cache": ("cold", "warm", "disabled"),
    "input": ("text", "image"),
    "clients": ("one", "two"),
    "end": ("eos", "stop", "limit", "disconnect"),
}
GIF = "R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=="
STOP = "END_OF_TASK"
SCHEMA = {"type": "object", "properties": {"data": {"type": "object"}}}


def inventory():
    seen = set()
    for values in itertools.product(*AXES.values()):
        key = "/".join(values)
        if key in seen:
            raise ValueError(key)
        seen.add(key)
        yield {"id": key, **dict(zip(AXES, values))}
    if len(seen) != 2304:
        raise ValueError("matrix size changed")


def turn(case, seed, client):
    chat = case["api"] == "chat"
    stream = case["wire"] == "sse"
    thinking = case["thinking"]
    end = case["end"]
    count = {"one": 1, "many": 2}.get(case["tools"], 0)
    # A peer must finish normally when its neighbour disconnects.
    if client and end == "disconnect":
        end = "eos"
    names = ["lookup", "inspect"][:count]
    text = f"okä🚀{client}"
    thought = "" if thinking == "off" else f"why{client}"
    prefix = {
        "off": "",
        "on": thought + "</think>",
        "budget": thought + "\n</think>\n\n",
    }[thinking]
    args = {"data": {"items": [client, {"quote": '"ä🚀'}]}}
    calls = "".join(
        f"<tool_call>\n<function={name}>\n<parameter=data>\n"
        + json.dumps(args["data"])
        + "\n</parameter>\n</function>\n</tool_call>"
        for name in names
    )
    reply = prefix + text + calls
    # In the byte vocabulary only these controls cost one ID.
    n = len(reply.encode()) - (len("</think>") - 1) * bool(thought)
    n -= count * (len("<tool_call></tool_call>") - 2)
    limit = n if end == "limit" else 1024
    reply += {"limit": "extra", "stop": STOP + "rest", "eos": "", "disconnect": ""}[end]
    messages = []
    if case["tools"] == "error_result":
        messages.append({"role": "user", "content": "check"})
        if chat:
            messages.extend(
                [
                    {
                        "role": "assistant",
                        "content": None,
                        "tool_calls": [
                            {
                                "type": "function",
                                "id": "prev",
                                "function": {"name": "lookup", "arguments": "{}"},
                            }
                        ],
                    },
                    {
                        "role": "tool",
                        "tool_call_id": "prev",
                        "content": "[tool_error]\nmissing",
                    },
                ]
            )
        else:
            messages.extend(
                [
                    {
                        "role": "assistant",
                        "content": [
                            {
                                "type": "tool_use",
                                "id": "prev",
                                "name": "lookup",
                                "input": {},
                            }
                        ],
                    },
                    {
                        "role": "user",
                        "content": [
                            {
                                "type": "tool_result",
                                "tool_use_id": "prev",
                                "is_error": True,
                                "content": "missing",
                            }
                        ],
                    },
                ]
            )
    parts = [{"type": "text", "text": f"synthetic {client}"}]
    if case["input"] == "image":
        parts.append(
            {"type": "image_url", "image_url": {"url": "data:image/gif;base64," + GIF}}
            if chat
            else {
                "type": "image",
                "source": {"type": "base64", "media_type": "image/gif", "data": GIF},
            }
        )
    if messages and not chat:
        messages[-1]["content"].extend(parts)
    else:
        messages.append({"role": "user", "content": parts})
    req = {
        "messages": messages,
        "model": "fixture",
        "stream": stream,
        "seed": seed,
        "max_tokens": limit,
        "cache_prompt": case["cache"] != "disabled",
        "chat_template_kwargs": {"native_qwen4": True},
        "crimson_options": {
            "include_context": True,
            "include_reasoning_usage": True,
            "include_cache_details": True,
            "include_timings": True,
            "include_progress": stream,
        },
    }
    if chat:
        req["reasoning_effort"] = "off" if not thought else "high"
        if thinking == "budget":
            req["thinking_budget_tokens"] = 4
        if stream:
            req["stream_options"] = {"include_usage": True}
    else:
        req["thinking"] = {"type": "enabled" if thought else "disabled"}
        if thinking == "budget":
            req["thinking"]["budget_tokens"] = 4
    if end == "stop":
        req["stop" if chat else "stop_sequences"] = ["other", STOP]
    if case["tools"] != "none":
        req["tools"] = [
            {"type": "function", "function": {"name": name, "parameters": SCHEMA}}
            if chat
            else {"name": name, "input_schema": SCHEMA}
            for name in names or ["lookup"]
        ]
    reason = "length" if end == "limit" else "tool_calls" if names else "stop"
    sequence = STOP if not chat and end == "stop" and not names else None
    if not chat:
        reason = (
            "stop_sequence"
            if sequence
            else {"length": "max_tokens", "tool_calls": "tool_use", "stop": "end_turn"}[
                reason
            ]
        )
    return {
        "request": req,
        "worker": {
            "reply": reply,
            "cached": 3 if case["cache"] == "warm" else 0,
            "disconnect": end == "disconnect",
        },
        "expect": {
            "text": text,
            "thinking": thought,
            "calls": [[name, args] for name in names],
            "reason": reason,
            "sequence": sequence,
            "image_tokens": 16 if len(parts) == 2 else 0,
            "output": n
            + {"eos": 1, "limit": 0, "stop": len(STOP), "disconnect": 0}[end],
        },
    }


def cases():
    for i, case in enumerate(inventory()):
        yield {
            **case,
            "turns": [
                turn(case, 2 * i + j + 1, j)
                for j in range(1 if case["clients"] == "one" else 2)
            ],
        }


if __name__ == "__main__":
    for row in cases():
        print(json.dumps(row, sort_keys=True))
