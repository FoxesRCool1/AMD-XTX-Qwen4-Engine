"""Run official clients in clean processes, then compare them to the wire."""

import csv
import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

from cases import turn
from wire import chat, events, messages, require, verify

SDK = Path(__file__).with_name("sdk")
VERSIONS = {
    ("python", "chat"): "3.68.0",
    ("python", "messages"): "0.84.0",
    ("typescript", "chat"): "6.47.0",
    ("typescript", "messages"): "0.91.1",
}


def scenarios(api):
    for wire in ("json", "sse"):
        for i, name in enumerate(
            ("plain", "stop", "thinking", "warm", "tool", "result", "invalid")
        ):
            row = {
                "api": api,
                "wire": wire,
                "input": "text",
                "end": "stop" if name == "stop" else "eos",
                "thinking": "on" if name == "thinking" else "off",
                "tools": {"tool": "one", "result": "error_result"}.get(name, "none"),
                "cache": "warm" if name == "warm" else "cold",
            }
            t = turn(row, 7000 + i + 10 * int(wire == "sse"), 0)
            req = t["request"]
            if name == "invalid":
                req["max_tokens"] = 0
            if name == "plain":
                del req["crimson_options"]
            yield dict(row, id=f"{api}/{wire}/{name}", name=name, **t)


def projected(expected, parsed, path="wire"):
    """All wire fields must survive parsing. SDKs can add defaults."""
    if isinstance(expected, dict):
        require(isinstance(parsed, dict), path)
        for k, v in expected.items():
            require(k in parsed, "missing field", path, k)
            projected(v, parsed[k], f"{path}.{k}")
    elif isinstance(expected, list):
        require(
            isinstance(parsed, list) and len(expected) == len(parsed), "array", path
        )
        for i, (a, b) in enumerate(zip(expected, parsed)):
            projected(a, b, f"{path}[{i}]")
    else:
        require(
            expected == parsed
            and isinstance(expected, bool) == isinstance(parsed, bool),
            "changed field",
            path,
        )


def replay(api, previous, data):
    """Compare the SDK's outgoing history with the actual prior response."""
    history = data["messages"]
    prefix = previous["messages"]
    require(history[: len(prefix)] == prefix, "lost previous prompt")
    assistant, result = history[len(prefix) : len(prefix) + 2]
    response = previous["final"]
    require(assistant["role"] == "assistant", "replay role")
    if api == "chat":
        msg = response["choices"][0]["message"]
        require(
            assistant["content"] == msg["content"]
            and len(assistant["tool_calls"]) == 1,
            "lost tool turn",
        )
        call = msg["tool_calls"][0]
        sent = assistant["tool_calls"][0]
        for field in ("id", "type"):
            require(sent[field] == call[field], "wrong tool", field)
        for field in ("name", "arguments"):
            require(
                sent["function"][field] == call["function"][field],
                "wrong function",
                field,
            )
        require(
            result["role"] == "tool" and result["tool_call_id"] == call["id"],
            "wrong tool result",
        )
    else:
        projected(response["content"], assistant["content"])
        key = next(b["id"] for b in response["content"] if b["type"] == "tool_use")
        block = result["content"][0]
        require(
            result["role"] == "user"
            and block["type"] == "tool_result"
            and block["tool_use_id"] == key
            and block["is_error"] is True,
            "wrong tool result",
        )


def compare(case, data, seen):
    require(data["request_id"].startswith("req-"), "request ID")
    if case["name"] == "invalid":
        err = json.loads(data["raw"])["error"]
        require(
            data["status"] == data["error"]["status"] == 400
            and err["type"] == "invalid_request_error",
            err,
        )
        require(not seen, "invalid request dispatched")
        return "EXPECTED_REJECT", "400 invalid_request_error"
    require(
        data["status"] == 200 and "error" not in data,
        "unexpected HTTP status",
        data.get("error"),
    )
    is_chat = case["api"] == "chat"
    parse = chat if is_chat else messages
    stream = case["wire"] == "sse"
    raw = parse(data["raw"], stream)
    verify(case, case, seen, raw, data["request_id"])
    if case["name"] == "result":
        require(seen["marked"], "missing tool error marker")
    final = data["final"]
    require(final["id"] == raw["id"], "mixed SDK id")
    usage = final["usage"]
    for k, value in raw["usage"].items():
        if isinstance(value, dict):
            require(
                all(usage[k][field] == v for field, v in value.items()),
                "usage",
                k,
                usage,
            )
        else:
            require(usage[k] == value, "usage", k, usage)
    notes = []
    if is_chat:
        choice = final["choices"][0]
        msg = choice["message"]
        require(
            choice["finish_reason"] == raw["reason"] and msg["content"] == raw["text"],
            "SDK answer",
            choice,
        )
        calls = [
            [c["id"], c["function"]["name"], json.loads(c["function"]["arguments"])]
            for c in msg.get("tool_calls") or []
        ]
        require(calls == raw["calls"], "SDK tool calls", calls)
        if raw["thinking"] and not msg.get("reasoning_content"):
            notes.append("reasoning_content absent in final helper")
        else:
            require(
                (msg.get("reasoning_content") or "") == raw["thinking"], "SDK thinking"
            )
    else:
        require(
            final["stop_reason"] == raw["reason"]
            and final["stop_sequence"] == raw["sequence"],
            "stop",
        )
        require(
            "".join(b.get("text", "") for b in final["content"]) == raw["text"], "text"
        )
        require(
            "".join(b.get("thinking", "") for b in final["content"]) == raw["thinking"],
            "thinking",
        )
        require(
            [
                [b["id"], b["name"], b["input"]]
                for b in final["content"]
                if b["type"] == "tool_use"
            ]
            == raw["calls"],
            "SDK tool",
        )
    if stream:
        parsed = data["events"]
        wire = [
            v for v in events(data["raw"]) if v != "[DONE]" and v.get("type") != "ping"
        ]
        projected(wire, parsed)
        if is_chat:
            require(
                parsed[-1]["choices"] == []
                and parsed[-1]["usage"]["total_tokens"] == usage["total_tokens"],
                "usage chunk",
            )
            thought = "".join(
                v["choices"][0]["delta"].get("reasoning_content", "")
                for v in parsed[:-1]
            )
            require(thought == raw["thinking"], "reasoning delta")
            require(all(v["id"] == raw["id"] for v in parsed), "mixed chunks")
        else:
            require(
                [v["type"] for v in parsed] == [v["type"] for v in wire],
                "message events",
            )
            for k, v in wire[-2]["usage"].items():
                require(parsed[-2]["usage"][k] == v, "parsed usage", k)
    else:
        projected(json.loads(data["raw"]), final)
    if raw["crimson"] and not final.get("crimson"):
        notes.append("crimson absent in final helper")
    elif raw["crimson"]:
        projected(raw["crimson"], final["crimson"])
    return "PASS", ", ".join(notes) or "wire and SDK agree"


def launch(language, root, config):
    with tempfile.TemporaryDirectory() as temp:
        tmp = Path(temp)
        env = {"PATH": os.environ["PATH"], "HOME": temp, "NO_PROXY": "127.0.0.1"}
        if language == "python":
            cmd = [root / "sdk-py/bin/python", "-IB", SDK / "python_client.py"]
        else:
            modules = (root / "sdk-ts/node_modules").resolve(strict=True)
            for package in ("openai", "@anthropic-ai/sdk", "typescript", "@types/node"):
                if not (modules / package / "package.json").is_file():
                    raise FileNotFoundError(f"missing TypeScript dependency {package}")
            (tmp / "node_modules").symlink_to(modules, target_is_directory=True)
            source = shutil.copy(SDK / "typescript_client.mts", tmp)
            subprocess.run(
                [
                    modules / ".bin/tsc",
                    "--noEmit",
                    "--target",
                    "es2022",
                    "--module",
                    "nodenext",
                    "--skipLibCheck",
                    "--strict",
                    source,
                ],
                check=True,
                cwd=tmp,
                env=env,
                timeout=60,
            )
            cmd = ["node", source]
        return subprocess.run(
            cmd,
            check=False,
            text=True,
            cwd=tmp,
            env=env,
            input=json.dumps(config),
            capture_output=True,
            timeout=90,
        )


def run(fixture, root, out):
    coverage = []
    for (language, api), version in VERSIONS.items():
        rows = list(scenarios(api))
        for row in rows:
            fixture.script(row["request"]["seed"], row["worker"])
        config = {
            "api": api,
            "port": fixture.port,
            "cases": [{k: r[k] for k in ("name", "id", "request")} for r in rows],
        }
        try:
            proc = launch(language, root, config)
        except (OSError, subprocess.SubprocessError) as exc:
            status = "BLOCKED" if isinstance(exc, OSError) else "FAIL"
            coverage.extend(
                [language, version, r["id"], status, str(exc)] for r in rows
            )
            continue
        if (
            proc.returncode
            and not proc.stdout
            and (
                "ModuleNotFoundError:" in proc.stderr
                or "ERR_MODULE_NOT_FOUND" in proc.stderr
            )
        ):
            reason = proc.stderr.strip().splitlines()[-1]
            coverage.extend(
                [language, version, r["id"], "BLOCKED", reason] for r in rows
            )
            continue
        path = out / f"{language}-{api}"
        path.with_suffix(".jsonl").write_text(proc.stdout)
        if proc.returncode:
            path.with_suffix(".log").write_text(proc.stderr)
            print(language, api, proc.stderr[-750:], flush=True)
        replies = [json.loads(line) for line in proc.stdout.splitlines()]
        require(len(replies) <= len(rows), "unexpected SDK output")
        for i, r in enumerate(rows):
            try:
                data = replies[i]
                require(
                    data["version"] == version and data["id"] == r["id"],
                    "version or case",
                )
                seen = fixture.script(r["request"]["seed"]).get("seen")
                data["seen"] = seen
                status, note = compare(r, data, seen)
                fixture.unique(data["request_id"], "req-")
                if r["name"] == "result":
                    replay(api, replies[i - 1], data)
                if status == "PASS":
                    answer = data["final"]
                    fixture.unique(
                        answer["id"], "chatcmpl-" if api == "chat" else "msg_"
                    )
                    if r["name"] == "tool":
                        key = (
                            answer["choices"][0]["message"]["tool_calls"][0]["id"]
                            if api == "chat"
                            else next(
                                b["id"]
                                for b in answer["content"]
                                if b["type"] == "tool_use"
                            )
                        )
                        fixture.unique(key, "call_")
            except (ValueError, TypeError, KeyError, IndexError, StopIteration) as exc:
                status, note = "FAIL", repr(exc)[:300]
            coverage.append([language, version, r["id"], status, note])
        path.with_suffix(".jsonl").write_text(
            "".join(json.dumps(row) + "\n" for row in replies)
        )
        if proc.returncode and len(replies) == len(rows):
            coverage[-1][-2:] = ["FAIL", "SDK process failed"]
    with (out / "sdk-coverage.csv").open("x", newline="") as f:
        writer = csv.writer(f)
        writer.writerow(["language", "version", "id", "status", "detail"])
        writer.writerows(coverage)
    errors = [row for row in coverage if row[3] not in {"PASS", "EXPECTED_REJECT"}]
    require(not errors, len(errors), "SDK cases failed", errors[:3])
    print(f"{len(coverage)} SDK cases passed")
