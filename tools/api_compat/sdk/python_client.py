"""Official SDKs with an in-memory raw response tap. No provider credentials."""

import json
import sys
from importlib.metadata import version

import httpx

config = json.load(sys.stdin)
chat = config["api"] == "chat"
base = f"http://127.0.0.1:{int(config['port'])}"
url = base + ("/v1/chat/completions" if chat else "/v1/messages")
taps = []


def guard(request):
    if str(request.url) != url or request.method != "POST":
        raise RuntimeError("unexpected SDK target")


def record(response):
    response.read()
    taps.append(
        {
            "status": response.status_code,
            "request_id": response.headers["x-request-id"],
            "raw": response.text,
            "messages": json.loads(response.request.content)["messages"],
        }
    )


def dump(obj):
    return obj.model_dump(mode="json", exclude_unset=True)


if chat:
    from openai import APIStatusError
    from openai import OpenAI as Client
else:
    from anthropic import Anthropic as Client
    from anthropic import APIStatusError

package = "openai" if chat else "anthropic"
transport = httpx.Client(
    trust_env=False, event_hooks={"request": [guard], "response": [record]}
)
with Client(
    api_key="dummy",
    base_url=base + ("/v1" if chat else ""),
    max_retries=0,
    timeout=10,
    http_client=transport,
) as client:
    api = client.chat.completions if chat else client.messages
    turns = {}
    for case in config["cases"]:
        req = case["request"]
        stream = req.pop("stream")
        if case["name"] == "result":
            history, key = turns[stream]
            result = req["messages"][2:]
            if chat:
                result[0]["tool_call_id"] = key
            else:
                result[0]["content"][0]["tool_use_id"] = key
            req["messages"] = [*history, *result]
        fields = {
            "messages",
            "model",
            "tools",
            "max_tokens",
            "stop",
            "stop_sequences",
            "stream_options",
            "thinking",
        }
        params = {k: v for k, v in req.items() if k in fields}
        params["extra_body"] = {k: v for k, v in req.items() if k not in fields}
        observed = {"id": case["id"], "version": version(package), "events": []}
        try:
            if stream:
                with api.stream(**params) as events:
                    for event in events:
                        if chat and event.type == "chunk":
                            observed["events"].append(dump(event.chunk))
                        elif not chat and event.type in {
                            "message_start",
                            "message_delta",
                            "message_stop",
                            "content_block_start",
                            "content_block_delta",
                            "content_block_stop",
                        }:
                            observed["events"].append(dump(event))
                    final = (
                        events.get_final_completion()
                        if chat
                        else events.get_final_message()
                    )
            else:
                final = api.create(**params)
            observed["final"] = dump(final)
            if case["name"] == "tool":
                if chat:
                    msg = final.choices[0].message
                    call = msg.tool_calls[0]
                    assistant = {
                        "role": "assistant",
                        "content": msg.content,
                        "tool_calls": [
                            {
                                "type": "function",
                                "id": call.id,
                                "function": {
                                    "name": call.function.name,
                                    "arguments": call.function.arguments,
                                },
                            }
                        ],
                    }
                else:
                    call = next(b for b in final.content if b.type == "tool_use")
                    assistant = {
                        "role": "assistant",
                        "content": observed["final"]["content"],
                    }
                turns[stream] = ([*req["messages"], assistant], call.id)
        except APIStatusError as exc:
            observed["error"] = {"status": exc.status_code, "type": type(exc).__name__}
        if len(taps) != 1:
            raise RuntimeError("missing response or unexpected retry")
        print(json.dumps({**observed, **taps.pop()}), flush=True)
