#!/usr/bin/env python3
"""Frozen synthetic sessions for todo/2026-12-16-h00.md (step 03, MA01). No GPU, no private chats.

  python3 -B tools/harness/h00_golden.py CLI --write FILE      record
  python3 -B tools/harness/h00_golden.py CLI --compare FILE    exit 1 on the first difference per session

CLI is the release `crimson` of a build state. Each session talks to a scripted loopback server
that sends its stream in seven-byte pieces. Recorded are every request the agent made, its events, the
tool order, the exit code and the project files. With a model file (AMD_ENGINE_MODEL or ~/Downloads)
each request is also rendered by `crimson render`, so the real template and tokenizer are covered.
Times, paths and session names are replaced. Text pieces are joined, because their size depends on TCP.
"""

import argparse
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile

from h00_server import prompt, server
from h00_sessions import APP, NOTES, SESSIONS, TEST

VOLATILE = re.compile(
    r"(?:_ms|_us)$|^(?:finished|created|wall|duration|decode|prefill|end_to_end|rounds_per_s|port)$"
)


def clean(value, names):
    if isinstance(value, dict):
        out = {}
        for key, item in value.items():
            if VOLATILE.search(key) and item is not None:
                out[key] = "$TIME"
            elif key in ("prompt", "state") and re.fullmatch(
                r"[0-9a-f]{64}", str(item)
            ):
                # Hashes over data that contains run times. `rendered` covers the prompt itself.
                out[key] = "$HASH"
            elif key == "artifact" and "duration_ms" in value:
                # The log of a check contains its run time. `tail` covers the text.
                out[key] = "$LOG"
            else:
                out[key] = clean(item, names)
        return out
    if isinstance(value, list):
        return [clean(v, names) for v in value]
    if isinstance(value, str):
        for old, new in names:
            value = value.replace(old, new)
        value = re.sub(r"\bin \d+\.\d+s\b", "in 0.000s", value)
        # The stored check log contains the run time, so its hash changes with every run.
        value = re.sub(r'(\\?"artifact\\?":\s*\\?")[0-9a-f]{64}', r"\1$LOG", value)
        return re.sub(r'(\\?"(?:finished|duration_ms)\\?":\s*)\d+', r"\g<1>0", value)
    return value


def intended(name, result, seen):
    """Removes changes that were made on purpose since the recording, and notes which ones occurred.

    F03: a new session says where it stores what, and /clear names place, size and what stays."""
    notes = [x for x in result.get("stderr", []) if x.startswith("agent: new session ")]
    result["stderr"] = [x for x in result.get("stderr", []) if x not in notes]
    for event in result.get("events", []):
        data = event.get("data")
        if isinstance(data, dict) and "active_context" in data:
            notes += [
                k for k in ("stored_in", "stored_bytes", "note") if data.pop(k, None)
            ]
    # F08 only changes the follow-up status immediately after these three errors.
    events = result.get("events", [])
    if (
        name in {"malformed-call", "unknown-tool", "cut-call"}
        and len(events) >= 2
        and events[-2]["event"] == "error"
        and events[-1]["event"] == "result"
        and isinstance(events[-1].get("data"), dict)
        and events[-1]["data"].get("ending") == "interrupted"
    ):
        del events[-1]["data"]["ending"]
        seen["F08"] = seen.get("F08", 0) + 1
    if notes:
        seen["F03"] = seen.get("F03", 0) + 1
    return result


def files(root):
    return {
        str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest()
        for p in sorted(root.rglob("*"))
        if p.is_file()
    }


def fixture_prompt(request):
    # The observer can push a check past 99 ms. One extra digit then changes the
    # fixture count. Use the original two-digit width for both admission and usage.
    # Keep the actual requests intact for comparison and real tokenization.
    messages = []
    for msg in request["messages"]:
        if msg.get("role") == "tool" and msg.get("name") == "run_check":
            content = re.sub(r'("duration_ms":)\d+', r"\g<1>10", msg["content"], count=1)
            msg = {**msg, "content": content}
        messages.append(msg)
    return prompt({"messages": messages})


def session(cli, name, model):
    options, lines, replies = SESSIONS[name]
    with tempfile.TemporaryDirectory(prefix="h00-golden-") as private:
        root = pathlib.Path(private, "project")
        root.mkdir()
        for path, text in {
            "app.py": APP,
            "test_app.py": TEST,
            "notes.md": NOTES,
        }.items():
            (root / path).write_text(text)
        before = files(root)
        env = {
            "PATH": os.environ["PATH"],
            "HOME": private,
            "AMD_AGENT_HOME": private + "/state",
            "LANG": "C.UTF-8",
        }
        seen = []
        http = server(replies, seen, render=fixture_prompt)
        command = [
            cli,
            "agent",
            "chat",
            "--workspace",
            str(root),
            "--session",
            "golden",
            "--events",
        ]
        done = subprocess.run(
            [*command, "--port", str(http.server_port), *options],
            input="\n".join(lines) + "\n",
            env=env,
            cwd=root,
            capture_output=True,
            text=True,
            timeout=120,
            check=False,
        )
        http.shutdown()
        http.server_close()
        project = hashlib.sha256(os.fsencode(root.resolve())).hexdigest()
        names = [
            (project, "$PROJECT"),
            (str(root), "$ROOT"),
            (private, "$PRIVATE"),
            (str(http.server_port), "$PORT"),
        ]
        events = []
        for line in done.stdout.splitlines():
            event = clean(json.loads(line), names)
            event.pop("seq")
            last = events[-1] if events else {}
            if (
                event["event"] in ("text", "side_text")
                and last.get("event") == event["event"]
                and last["request"] == event["request"]
            ):
                last["data"] += event["data"]
            else:
                events.append(event)
        requests = [clean(r, names) for r in seen]
        result = {
            "input": lines,
            "options": options,
            "exit": done.returncode,
            "stderr": clean(done.stderr, names).splitlines(),
            "requests": requests,
            "events": events,
            "tools": [e["data"]["name"] for e in events if e["event"] == "tool_start"],
            "project_unchanged": files(root) == before,
        }
        if model:
            result["rendered"] = [render(cli, r, model, env) for r in requests]
        return result


def sha(text):
    return hashlib.sha256(text.encode()).hexdigest()


def render(cli, request, model, env):
    done = subprocess.run(
        [cli, "--model", model, "render"],
        input=json.dumps(request),
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )
    if done.returncode:
        return {"error": done.stderr.splitlines()[-1]}
    text, _, tail = done.stdout.rpartition("\n---\n")
    total, ids = re.match(r"(\d+) tokens: (\[.*\])", tail).groups()
    return {
        "tokens": int(total),
        "ids_sha256": sha(ids),
        "prompt_sha256": sha(text),
    }


def first_difference(old, new, path="$"):
    if type(old) is not type(new):
        return f"{path}: {str(old)[:160]!r} -> {str(new)[:160]!r}"
    if isinstance(old, dict):
        for key in [*old, *(k for k in new if k not in old)]:
            if key not in new or key not in old:
                return f"{path}.{key}: {'missing' if key not in new else 'new'}"
            if found := first_difference(old[key], new[key], f"{path}.{key}"):
                return found
    elif isinstance(old, list):
        for i, (a, b) in enumerate(zip(old, new, strict=False)):
            if found := first_difference(a, b, f"{path}[{i}]"):
                return found
        if len(old) != len(new):
            return f"{path}: {len(old)} -> {len(new)} entries"
    elif old != new:
        return f"{path}: {str(old)[:160]!r} -> {str(new)[:160]!r}"
    return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("cli", type=pathlib.Path)
    parser.add_argument("--write", type=pathlib.Path)
    parser.add_argument("--compare", type=pathlib.Path)
    args = parser.parse_args()
    cli = str(args.cli.resolve())
    default = (
        pathlib.Path.home() / "Downloads/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"
    )
    model = os.environ.get("AMD_ENGINE_MODEL") or (
        str(default) if default.is_file() else None
    )
    found = {name: session(cli, name, model) for name in SESSIONS}
    version = subprocess.run(
        [cli, "--version"], capture_output=True, text=True, check=True
    ).stdout.strip()
    if args.write:
        args.write.write_text(
            json.dumps(
                {"version": version, "sessions": found}, ensure_ascii=False, indent=1
            )
            + "\n"
        )
    bad, changed = 0, {}
    if args.compare:
        golden = json.loads(args.compare.read_text())
        for name, old in golden["sessions"].items():
            # The file keeps what was recorded. Rules added since then apply to both sides.
            old, new = clean(old, []), intended(name, found.get(name, {}), changed)
            if not model:
                old.pop("rendered", None)
            difference = first_difference(old, new)
            bad += difference is not None
            print(
                f"{'ok  ' if difference is None else 'DIFF'} {name} {difference or ''}"
            )
        print(f"intended changes, by finding and sessions: {changed or 'none'}")
        print(
            f"{golden['version']} -> {version}"
            + ("" if model else ", real tokenizer SKIPPED: no model file")
        )
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
