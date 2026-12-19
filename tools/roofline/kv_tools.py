"""One private chat with real read and check results, on a dedicated guarded worker."""

import argparse
import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kv_capture import probe
from toolcalls import form
from xtx_guard import require

FILE = "release.json"
CHECK = """import json
from pathlib import Path
row = json.loads(Path("release.json").read_text())
assert row["version"] == 19 and row["approved"] is True
print("PASS", row["identifier"])
"""


def schema(name, description):
    return {
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": {
                "type": "object",
                "properties": {"path": {"type": "string", "enum": [FILE]}},
                "required": ["path"],
                "additionalProperties": False,
            },
        },
    }


def encode_chat(api, body):
    # Render, count and generate through Local.send. Tool declaration key
    # order is visible to the template, so the wire encoding must agree.
    preview = api.send("/apply-template", body)
    ids = api.send("/tokenize", body)["tokens"]
    return preview["prompt"].encode(), ids


def fixture(api, model, target):
    tools = [
        schema("read_file", "Read a local file."),
        schema("check_release", "Run the local release validation on the file."),
    ]
    body = {
        "tools": tools,
        "model": model,
        "temperature": 0,
        "presence_penalty": 0,
        "seed": 1,
        "cache_prompt": True,
        "max_tokens": 160,
        "chat_template_kwargs": {"enable_thinking": False},
    }
    n, pad = target // 25, 0
    for _ in range(12):
        data = probe.document(11, n, pad)[0].removesuffix(probe.QUESTION)
        task = (
            "End of historical archive. For the current release, first use read_file on release.json. "
            "After seeing the file, use check_release on it. Wait for the result. "
            "If the check succeeds, return just the identifier from the file."
        )
        body["messages"] = [{"role": "user", "content": data + task}]
        rendered, ids = encode_chat(api, body)
        delta = target - len(ids)
        if not delta:
            require((data + task).encode() in rendered, "truncated tool input")
            return body
        if 0 < delta <= 128:
            pad += delta
        else:
            n += round((delta - 64) * n / len(ids))
    raise ValueError("could not fit tool prompt")


def run(api, target, folder, log):
    body = fixture(api, api.send("/v1/models")["data"][0]["id"], target)
    path = folder / FILE
    identifier = "QZ-73915"
    path.write_text(
        json.dumps({"identifier": identifier, "version": 19, "approved": True})
    )
    previous = []
    previous_prompt = []
    calls = set()
    for expected in ("read_file", "check_release", None):
        rendered, ids = encode_chat(api, body)
        common = probe.prefix(previous, ids)
        require(common >= len(previous_prompt), "tool history was rewritten")
        for entry in body["messages"]:
            if entry["role"] in ("tool", "user"):
                require(entry["content"].encode() in rendered, "missing evidence")
        started = time.monotonic()
        reply = api.send("/v1/chat/completions", body)
        elapsed = time.monotonic() - started
        choice = reply["choices"][0]
        msg, stop = choice["message"], choice["finish_reason"]
        usage, timings = reply["usage"], reply["timings"]
        row = {
            **probe.fingerprint(body, rendered, ids),
            "response": msg,
            "common": common,
            "stop": stop,
            "usage": usage,
            "timings": timings,
            "seconds": elapsed,
        }
        print(json.dumps(row), file=log, flush=True)
        probe.check_counts(row, len(ids), bool(previous), common)
        if previous:
            # Matching input IDs and reusable recurrent state have separate
            # limits. A checkpoint replays the last partial physical chunk.
            prefix = timings["prefix_n"]
            hits = timings["cache_n"]
            require(len(previous_prompt) <= prefix <= common, "tool prefix mismatch")
            require(hits <= prefix, "reused beyond matched tool input")
            if hits < len(previous_prompt) - 1:
                require(
                    timings["resume"] == "checkpoint"
                    and hits == (len(previous_prompt) - 1) // 2048 * 2048,
                    "unexpected tool checkpoint",
                )
        records = (Path(log.name).parent / "tokens.jsonl").read_text().splitlines()
        generated = json.loads(records[-1])
        require(generated["prompt_n"] == len(ids), "wrong tool token log")
        previous_prompt = ids
        previous = ids + generated["ids"]
        raw = msg.get("tool_calls") or []
        if expected is None:
            require(
                not raw and stop == "stop" and msg["content"].strip() == identifier,
                "wrong final evidence",
            )
            break
        parsed, errors = form(body["tools"], raw)
        require(
            stop == "tool_calls"
            and not errors
            and parsed == [(expected, {"path": FILE})],
            f"unexpected tool decision: {parsed} {errors}",
        )
        call = raw[0]["id"]
        require(call and call not in calls, "duplicate call ID")
        calls.add(call)
        # Dispatch only these two fixed operations. No generated path or code is executed.
        if expected == "read_file":
            result = path.read_text()
        else:
            result = subprocess.run(
                [sys.executable, "-IB", "-c", CHECK],
                cwd=folder,
                timeout=5,
                capture_output=True,
                text=True,
                check=True,
            ).stdout
        receipt = {"role": "tool", "tool_call_id": call, "content": result}
        print(json.dumps(receipt), file=log, flush=True)
        body["messages"].extend([msg, receipt])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--tokens", type=int, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    with (
        tempfile.TemporaryDirectory(dir=args.out.parent) as tmp,
        args.out.open("x") as log,
    ):
        run(probe.Local(args.port), args.tokens, Path(tmp), log)
