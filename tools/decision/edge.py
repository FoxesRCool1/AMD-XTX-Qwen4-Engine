"""Loopback-only API parity probes with no transcript logs."""

import hashlib
import json
import sys
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from agent import TOOLS, post

URL = "http://127.0.0.1:18971"


def entry(path, opts):
    req = {
        "model": "amd-engine",
        "max_tokens": 48,
        "temperature": 0,
        "seed": 11,
        "cache_prompt": False,
        "messages": [{"role": "user", "content": "Compute 309 plus 47. Give the result."}],
    } | opts
    then = time.monotonic()
    events = []
    try:
        with post(URL, path, req, 120) as response:
            if req.get("stream"):
                for line in response:
                    if line.startswith(b"data: ") and line.strip() != b"data: [DONE]":
                        events.append(json.loads(line[6:]))
            else:
                events.append(json.load(response))
    except urllib.error.HTTPError as error:
        if error.code not in (400, 422):
            raise
        return {"error": error.code}
    text = []
    stops = []
    tokens = []
    for event in events:
        if "error" in event:
            raise RuntimeError("engine error")
        for choice in event.get("choices", []):
            m = choice.get("message", choice.get("delta", {}))
            for k in ("reasoning_content", "content"):
                if m.get(k):
                    text.append(m[k])
            for t in m.get("tool_calls", []):
                f = t["function"]
                text.extend((f.get("name") or "", f.get("arguments") or ""))
            if choice.get("finish_reason"):
                stops.append(choice["finish_reason"])
        if event.get("stop_reason"):
            stops.append(event["stop_reason"])
        if event.get("delta", {}).get("stop_reason"):
            stops.append(event["delta"]["stop_reason"])
        for c in event.get("content", []) + [event.get("delta", {})]:
            for k in ("text", "thinking"):
                if c.get(k):
                    text.append(c[k])
        u = event.get("usage", {})
        n = u.get("output_tokens", u.get("completion_tokens"))
        if n is not None:
            tokens.append(n)
    if not stops or not text or not tokens or max(tokens) > req["max_tokens"]:
        raise RuntimeError(("missing output, finish or usage", path, stops, tokens))
    return {
        "stop": stops,
        "generated": max(tokens),
        "digest": hashlib.sha256("".join(text).encode()).hexdigest(),
        "elapsed": time.monotonic() - then,
    }


def run(out):
    oa = "v1/chat/completions"
    an = "v1/messages"
    stream = {"stream": True, "stream_options": {"include_usage": True}}
    cases = [
        (oa, {"reasoning_effort": None}),
        (oa, {"max_tokens": 1}),
        (oa, stream | {"thinking_budget_tokens": 0}),
        (oa, stream | {"reasoning_effort": "xhigh", "max_tokens": 7}),
        (oa, {"reasoning_effort": "off", "chat_template_kwargs": {"enable_thinking": True}}),
        (oa, {"reasoning_effort": "bad"}),
        (
            oa,
            {
                "messages": [{"role": "user", "content": "Read README.md"}],
                "tools": TOOLS,
                "tool_choice": {"type": "function", "function": {"name": "read"}},
            },
        ),
        (an, {"thinking": {"type": "disabled"}}),
        (an, {"stream": True, "thinking": {"type": "enabled", "budget_tokens": 8}}),
        (an, {"output_config": {"effort": "low"}}),
    ]
    values = [entry(*v) for v in cases]
    with post(
        URL,
        oa,
        {
            "model": "amd-engine",
            "messages": [{"role": "user", "content": "Count to 300."}],
            "max_tokens": 1024,
            "stream": True,
        },
        90,
    ) as r:
        if not r.readline():
            raise ValueError("empty stream")
    values.append(entry(*cases[0]))
    if values[-1].get("digest") != values[0].get("digest"):
        raise ValueError("retry changed output")
    with ThreadPoolExecutor(2) as pool:

        def dispatch(n):
            return entry(
                oa,
                {
                    "messages": [
                        {"role": "user", "content": f"Explain the smallest prime greater than {n}."}
                    ],
                    "max_tokens": 128,
                },
            )

        values += list(pool.map(dispatch, [73, 111]))
    with urllib.request.urlopen(URL + "/metrics", timeout=10) as r:
        (out / "end.metrics").write_bytes(r.read())
    (out / "api.json").write_text(json.dumps(values, indent=2))
    if any((i == 5) != ("error" in v) for i, v in enumerate(values) if i != 4):
        raise ValueError("unexpected rejection or acceptance")
    return len(values)


if __name__ == "__main__":
    print(run(Path(sys.argv[1])))
