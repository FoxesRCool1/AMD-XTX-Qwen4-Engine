"""Independent, strict reconstruction of the supported HTTP response shapes."""

import json


def require(condition, *details):
    if not condition:
        raise ValueError(details)


def events(raw):
    for frame in raw.replace("\r\n", "\n").split("\n\n"):
        payload = []
        name = None
        for line in frame.split("\n"):
            if line.startswith("data:"):
                payload.append(line[5:].lstrip(" "))
            elif line.startswith("event:"):
                name = line[6:].strip()
            elif line and not line.startswith(":"):
                raise ValueError(("invalid SSE line", line))
        if payload:
            data = "\n".join(payload)
            value = data if data == "[DONE]" else json.loads(data)
            if name:
                require(name == value["type"], name, value)
            yield value


def chat(raw, streaming):
    progress = []
    calls = []
    if streaming:
        rows = list(events(raw))
        require(rows[-1] == "[DONE]" and rows.count("[DONE]") == 1, "bad terminal")
        rows.pop()
        require(rows[-1]["choices"] == [] and rows[-1]["usage"], "final usage")
        usage = rows.pop()
        require(all(v["id"] == usage["id"] for v in rows), "mixed IDs")
        require(rows[0]["choices"][0]["delta"]["role"] == "assistant", "role")
        text, thinking = "", ""
        for pos, row in enumerate(rows):
            require(
                len(row["choices"]) == 1 and not row.get("usage"), "duplicate usage"
            )
            choice = row["choices"][0]
            require(choice["index"] == 0, choice)
            require(
                (choice["finish_reason"] is not None) == (pos == len(rows) - 1),
                "finish",
            )
            delta = choice["delta"]
            if "prompt_progress" in row:
                require(
                    not delta and not text and not thinking and not calls,
                    "late progress",
                )
                progress.append(row["prompt_progress"])
            if delta.get("reasoning_content"):
                require(not text and not calls, "late reasoning")
                thinking += delta["reasoning_content"]
            if delta.get("content"):
                require(not calls, "late content")
                text += delta["content"]
            for item in delta.get("tool_calls", []):
                index = item["index"]
                f = item["function"]
                if "id" in item:
                    require(index == len(calls) and item["type"] == "function", item)
                    calls.append([item["id"], f["name"], ""])
                require(index == len(calls) - 1 and index >= 0, item)
                calls[index][2] += f["arguments"]
        obj = rows[-1]
    else:
        obj = usage = json.loads(raw)
        choice = obj["choices"][0]
        msg = choice["message"]
        require(msg["role"] == "assistant", msg)
        text, thinking = msg["content"] or "", msg.get("reasoning_content", "")
        for item in msg.get("tool_calls", []):
            require(item["type"] == "function", item)
            f = item["function"]
            calls.append([item["id"], f["name"], f["arguments"]])
    for call in calls:
        call[2] = json.loads(call[2])
    return {
        "id": obj["id"],
        "text": text,
        "thinking": thinking,
        "calls": calls,
        "reason": choice["finish_reason"],
        "sequence": None,
        "usage": usage["usage"],
        "progress": progress,
        "crimson": obj.get("crimson"),
        "timings": obj["timings"],
    }


def messages(raw, streaming):
    progress = []
    if streaming:
        rows = list(events(raw))
        require(
            [v["type"] for v in rows[-2:]] == ["message_delta", "message_stop"],
            "terminal",
        )
        require(rows[0]["type"] == "message_start", "message_start")
        obj, last = rows[0]["message"], rows[-2]
        require(not obj["content"] and obj["stop_reason"] is None, obj)
        blocks = []
        active = None
        for v in rows[1:-2]:
            kind = v["type"]
            if kind == "ping":
                if "crimson" in v:
                    require(not blocks and active is None, "late progress")
                    progress.append(v["crimson"]["prompt_progress"])
                continue
            require(v["index"] == len(blocks), v)
            if kind == "content_block_start":
                require(active is None, "unclosed block")
                active = v["content_block"]
                args = ""
            elif kind == "content_block_stop":
                require(active is not None, "extra close")
                if active["type"] == "tool_use":
                    active["input"] = json.loads(args)
                blocks.append(active)
                active = None
            else:
                require(kind == "content_block_delta" and active is not None, kind)
                d = v["delta"]
                key = active["type"]
                if key == "tool_use":
                    require(d["type"] == "input_json_delta", d)
                    args += d["partial_json"]
                else:
                    require(d["type"] == key + "_delta", d)
                    active[key] += d[key]
        require(active is None, "missing block stop")
        end = last["delta"]
        usage = {**obj["usage"], **last["usage"]}
    else:
        obj = end = last = json.loads(raw)
        usage, blocks = obj["usage"], obj["content"]
    require(obj["type"] == "message" and obj["role"] == "assistant", "envelope")
    kinds = [b["type"] for b in blocks]
    order = ["thinking", "text", "tool_use"]
    require(kinds == sorted(kinds, key=order.index), kinds)
    require(
        kinds.count("thinking") <= 1 and kinds.count("text") <= 1, "duplicate block"
    )
    return {
        "id": obj["id"],
        "text": "".join(b.get("text", "") for b in blocks),
        "thinking": "".join(b.get("thinking", "") for b in blocks),
        "calls": [
            [b["id"], b["name"], b["input"]] for b in blocks if b["type"] == "tool_use"
        ],
        "reason": end["stop_reason"],
        "sequence": end["stop_sequence"],
        "usage": usage,
        "progress": progress,
        "crimson": last.get("crimson"),
    }


def verify(case, turn, seen, response, request_id):
    expected = turn["expect"]
    for field in ("text", "thinking", "reason", "sequence"):
        require(
            response[field] == expected[field], field, response[field], expected[field]
        )
    require(
        [c[1:] for c in response["calls"]] == expected["calls"],
        "calls",
        response["calls"],
    )
    total, cached = seen["total"], turn["worker"]["cached"]
    output, images = expected["output"], expected["image_tokens"]
    reasoning = len(expected["thinking"].encode())
    if case["api"] == "chat":
        details = {"cached_tokens": cached}
        if images:
            details["image_tokens"] = images
        usage = {
            "prompt_tokens": total,
            "completion_tokens": output,
            "total_tokens": total + output,
            "prompt_tokens_details": details,
            "completion_tokens_details": {"reasoning_tokens": reasoning},
        }
    else:
        usage = {
            "input_tokens": total - cached,
            "cache_read_input_tokens": cached,
            "cache_creation_input_tokens": 0,
            "output_tokens": output,
        }
    require(response["usage"] == usage, "usage", response["usage"], usage)
    d = response["crimson"]
    if "crimson_options" not in turn["request"]:
        require(d is None and not response["progress"], "default diagnostics")
        return
    require(d["request_id"] == request_id, "correlation")
    require(
        d["cache"]
        == {
            "fresh_tokens": total - cached,
            "cached_tokens": cached,
            "image_tokens": images,
        },
        d,
    )
    require(d["reasoning_tokens"] == reasoning, d)
    require(
        d["context"]
        == {
            "capacity": 131072,
            "prompt_tokens": total,
            "remaining_tokens": 131072 - total,
            "requested_max_tokens": seen["max"],
            "effective_max_tokens": seen["max"],
            "reduction_reason": None,
        },
        d,
    )
    t = d["timings"]
    require(
        t["prompt_ms"] == 250
        and t["predicted_ms"] == 500
        and t["queue_ms"] == 1
        and t["ttft_ms"] == 260
        and t["total_ms"] == 751
        and t["prompt_per_second"] == (total - cached) / 0.25
        and t["predicted_per_second"] == output / 0.5,
        t,
    )
    if "timings" in response:
        require(all(response["timings"][k] == v for k, v in t.items()), t)
    progress = response["progress"]
    require(
        [p["processed"] for p in progress]
        == ([cached, total] if case["wire"] == "sse" else []),
        progress,
    )
    require(
        all(p["total"] == total and p["cache"] == cached for p in progress), progress
    )
