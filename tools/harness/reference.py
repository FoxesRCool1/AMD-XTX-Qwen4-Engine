"""One disposable loopback process. Save visible outputs only."""

import json
import time
import urllib.request as http

URL = "http://127.0.0.1:18971/"
req = {
    "model": "amd-engine",
    "seed": 11,
    "temperature": 0,
    "max_tokens": 128,
    "chat_template_kwargs": {"enable_thinking": False},
}


def chat(prompt, **extra):
    body = dict(req, messages=[{"role": "user", "content": prompt}], **extra)
    return http.urlopen(
        URL + "v1/chat/completions", json.dumps(body).encode(), timeout=120
    )


def visible(*args, **kwargs):
    with chat(*args, **kwargs) as r:
        v = json.load(r)["choices"][0]["message"]
        v.pop("reasoning_content", None)
        print(json.dumps(v))
        return v


assert "712" in visible("Compute 307 + 405.")["content"]
tool = {"name": "list_files", "parameters": {"type": "object", "properties": {}}}
msg = visible(
    "List the files.",
    tools=[{"type": "function", "function": tool}],
    tool_choice="required",
)
assert msg["tool_calls"][0]["function"]["name"] == "list_files"
with chat("Count from 1 to 500, one number per line.", stream=True) as r:
    assert any(line.startswith(b"data:") for line in r)
for _ in range(100):
    with http.urlopen(URL + "health", timeout=5) as r:
        if not json.load(r)["pending"]:
            break
    time.sleep(0.1)
else:
    raise RuntimeError("request still pending")
with http.urlopen(URL + "metrics") as r:
    print([x for x in r.read().decode().splitlines() if "disconnect" in x])
