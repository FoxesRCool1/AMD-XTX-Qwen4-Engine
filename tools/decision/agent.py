"""One fixed effort per actual assignment. No grader, task identifier or solution in this API."""

import json
import subprocess
import time
import urllib.request

PROMPT = """Solve the user's repository issue in the current working tree. Inspect the code, implement a minimal fix and run relevant tests. Use the supplied tools. You can edit with terminal (including Python scripts) or patch (unified git diff). Do not commit. Leave your final changes in the workspace. Use focused searches, edit as soon as the cause is clear, and avoid repeated exploration. Aim to finish in 10 tool rounds. Once verified, stop calling tools. Give a brief factual report including tests, failures and limitations."""
TOOLS = [
    {
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": {"type": "object", "properties": {arg: {"type": "string"}}, "required": [arg]},
        },
    }
    for name, arg, description in [
        ("read", "path", "Read a text file"),
        ("search", "pattern", "Find literal text in tracked files"),
        ("patch", "diff", "Apply a unified git diff"),
        ("terminal", "command", "Run a bash command in the repository"),
    ]
]


def params(arm):
    if arm == "default":
        return {}
    if arm == "off":
        return {"chat_template_kwargs": {"enable_thinking": False}}
    if arm not in ("low", "high", "xhigh"):
        raise ValueError("unapproved effort")
    return {"reasoning_effort": arm}


def post(url, path, data, timeout):
    if url != "http://127.0.0.1:18971":
        raise ValueError("dedicated local backend required")
    req = urllib.request.Request(
        url + "/" + path, data=json.dumps(data).encode(), headers={"Content-Type": "application/json"}
    )
    return urllib.request.urlopen(req, timeout=timeout)


def chat(url, req, deadline):
    text, reason, tools, finish, timing, count = "", "", {}, None, None, None
    start = time.monotonic()
    stamps = {}
    with post(url, "v1/chat/completions", req, deadline - start) as stream:
        for line in stream:
            now = time.monotonic()
            if now > deadline:
                raise TimeoutError
            if not line.startswith(b"data: "):
                continue
            if line.strip() == b"data: [DONE]":
                break
            piece = json.loads(line[6:])
            if "error" in piece:
                raise RuntimeError("engine error, stop GPU work")
            if "usage" in piece:
                count = piece["usage"]["completion_tokens"]
            if "timings" in piece:
                timing = piece["timings"]
            for choice in piece["choices"]:
                delta = choice["delta"]
                if delta.get("content"):
                    stamps.setdefault("visible_s", now - start)
                    text += delta["content"]
                reason += delta.get("reasoning_content") or ""
                for part in delta.get("tool_calls", []):
                    call = tools.setdefault(
                        part["index"], {"type": "function", "function": {"name": "", "arguments": ""}}
                    )
                    if part.get("id"):
                        call["id"] = part["id"]
                    for key in ("name", "arguments"):
                        call["function"][key] += part["function"].get(key) or ""
                if choice.get("finish_reason"):
                    finish = choice["finish_reason"]
                    if tools:
                        stamps["tool_complete_s"] = now - start
    if not timing or not count or count != timing["predicted_n"]:
        raise RuntimeError("unaccounted generation")
    msg = {"role": "assistant", "content": text}
    if tools:
        msg["tool_calls"] = list(tools.values())
    if reason:
        msg["reasoning_content"] = reason
    stats = {
        k: timing[k]
        for k in (
            "ttft_ms",
            "prompt_n",
            "cache_n",
            "prefix_n",
            "predicted_n",
            "load_ms",
            "prompt_ms",
            "predicted_ms",
            "swap_ms",
            "evicted_n",
            "total_ms",
        )
    }
    for label, field in [("reasoning", reason), ("visible", text)]:
        with post(url, "tokenize", {"content": field}, 10) as r:
            stats[label + "_retokenized"] = len(json.load(r)["tokens"])
    return msg, finish, {**stats, **stamps, "elapsed_s": time.monotonic() - start}


def solve(statement, arm, seed, limits, url, tool):
    messages = [{"role": "system", "content": PROMPT}, {"role": "user", "content": statement}]
    start = time.monotonic()
    deadline = start + limits["seconds"]
    data = {"calls": [], "tools": [], "generated": 0, "stop": "round_limit"}
    try:
        for n in range(limits["rounds"] + 1):
            left = limits["generated"] - data["generated"]
            if left <= 0:
                data["stop"] = "token_limit"
                break
            if time.monotonic() >= deadline:
                raise TimeoutError
            req = dict(
                messages=messages,
                model="amd-engine",
                tools=TOOLS,
                seed=seed,
                max_tokens=min(limits["call"], left),
                stream=True,
                stream_options={"include_usage": True},
                **params(arm),
            )
            msg, finish, stats = chat(url, req, deadline)
            if n == 0 and stats["cache_n"]:
                raise RuntimeError("foreign prefix")
            data["calls"].append(stats)
            data["generated"] += stats["predicted_n"]
            messages.append(msg)
            calls = msg.get("tool_calls", [])
            if finish != "tool_calls" or not calls:
                data["stop"] = (
                    "complete"
                    if finish == "stop" and not calls and msg["content"].strip()
                    else "truncated_or_empty"
                )
                break
            if n == limits["rounds"] or len(calls) > 16:
                break
            for call in calls:
                func = call["function"]
                args = json.loads(func["arguments"])
                then = time.monotonic()
                if deadline - then < 1:
                    raise TimeoutError
                code, out = tool(func["name"], args, min(30, deadline - then), limits["tool_bytes"])
                messages.append(
                    {
                        "role": "tool",
                        "tool_call_id": call["id"],
                        "content": f"round {n + 1}/{limits['rounds']} exit {code}\n{out}",
                    }
                )
                data["tools"].append(
                    {"name": func["name"], "exit": code, "seconds": time.monotonic() - then}
                )
    except (TimeoutError, subprocess.TimeoutExpired):
        data["stop"] = "timeout"
    except (KeyError, ValueError, TypeError):
        data["stop"] = "invalid_call"
    data["seconds"] = time.monotonic() - start
    if data["seconds"] > limits["seconds"]:
        data["stop"] = "timeout"
    return data
