"""Measure five interrupted turns on a saved CLI using only scripted loopback replies."""

import argparse
import hashlib
import json
import subprocess
import threading
from pathlib import Path

from session_state import saved
from test_cli import TestAgent

# Use the real turn loop and store. A valid edit precedes the invalid call
# to detect any premature execution while validating the assistant group.
CASES = {
    "invalid": "unexpected argument typo",
    "repeat": "repeated failure without new evidence",
    "rounds": "tool round limit",
    "tokens": "generation budget exhausted",
    "deadline": "deadline exceeded",
}


def response(message, tokens=1):
    finish = "tool_calls" if "tool_calls" in message else "stop"
    return {
        "choices": [{"message": message, "finish_reason": finish}],
        "usage": {"completion_tokens": tokens},
    }


def calls(case):
    if case == "invalid":
        return [
            (
                "apply_patch",
                {"path": "added.py", "version": "new", "old": "", "new": "bad"},
            ),
            ("read_range", {"path": "a.py", "typo": "unexpected"}),
        ]
    if case == "repeat":
        return [("read_range", {"path": "missing.py"})]
    return [("list_files", {})]


def measure(cli, case, close=False):
    fixture = TestAgent()
    release = threading.Event()
    requests = []

    def reply(req):
        requests.append(req)
        n = len(requests)
        if not req.get("tools") or req.get("tool_choice") == "none":
            # There is no passing check. This claim must never be shown.
            return response({"content": "I tested it. All tests passed."})
        if case == "deadline" and n == 1:
            release.wait(5)
            return response({"content": "Late response"})
        group = [
            {
                "id": f"tool_{n}_{i}",
                "function": {"name": name, "arguments": json.dumps(a)},
            }
            for i, (name, a) in enumerate(calls(case))
        ]
        return response(
            {"tool_calls": group}, min(req["max_tokens"], 8 if n == 1 else 512)
        )

    try:
        fixture.setUp()
        fixture.bin = str(cli)
        (fixture.project / "a.py").write_text("a = 1\n")
        flags = fixture.endpoint(reply)
        proc = subprocess.run(
            fixture.cmd(
                "run",
                *flags,
                "--mode",
                "isolated-edit",
                "--stable-tool-results",
                *(["--close-turns"] if close else []),
                "--rounds",
                "1" if case == "rounds" else "6",
                "--tokens",
                "520" if case == "tokens" else "4096",
                "--seconds",
                "2" if case == "deadline" else "10",
                "Inspect a.py and fix the issue.",
            ),
            capture_output=True,
            text=True,
            timeout=15,
            check=False,
            env=fixture.env,
        )
        with fixture.db() as db:
            kind, data, stable, head = db.execute(
                "select kind,data,stable,state from events order by seq desc limit 1"
            ).fetchone()
        state = saved(next(fixture.root.rglob("history.sqlite")), head)
        error = json.loads(data).get("error")
        if not requests or (proc.returncode and error != CASES[case]):
            raise ValueError(f"{case}: unexpected failure {proc.stderr}")
        if (
            state["tree"] != state["base"]
            or state["pending"]
            or fixture.call("diff")["diff"]
        ):
            raise ValueError(f"{case}: partial effect")
        if (fixture.project / "added.py").exists() or (
            fixture.project / "a.py"
        ).read_text() != "a = 1\n":
            raise ValueError(f"{case}: checkout changed")
        result = {} if proc.returncode else json.loads(proc.stdout)["data"]
        answer = result.get("answer", "")
        last = state["messages"][-1]
        closed = bool(
            answer
            and kind == "turn"
            and stable
            and last["role"] == "assistant"
            and last["content"] == answer
        )
        detail = {}
        if close:
            ending = "blocked" if case in ("invalid", "repeat") else "budget"
            expected = {
                "invalid": 0,
                "repeat": 2,
                "rounds": 1,
                "tokens": 1,
                "deadline": 0,
            }
            status = fixture.call("status")
            if (
                not closed
                or json.loads(data)["status"] != ending
                or result["status"]["ending"] != ending
                or status["ending"] != ending
                or status["counters"]["tools"] != expected[case]
                or requests[-1].get("tools")
                or requests[-1]["max_tokens"] != 512
                or not all(
                    k in answer for k in ("Changed", "Checked", "Failed", "Unverified")
                )
                or "tested" in answer.lower()
            ):
                raise ValueError(f"{case}: unsafe closing answer")
            if case == "tokens" and requests[0]["max_tokens"] != 8:
                raise ValueError("closing reserve missing")
            if case in ("invalid", "repeat"):
                feedback = [
                    json.loads(m["content"])
                    for m in requests[2]["messages"]
                    if m["role"] == "tool"
                ]
                if (
                    len(requests) != 4
                    or (
                        case == "invalid"
                        and (
                            len(feedback) != 4
                            or any(
                                CASES[case] not in f["error"] for f in feedback[1::2]
                            )
                        )
                    )
                    or (case == "repeat" and sum("notice" in f for f in feedback) != 1)
                ):
                    raise ValueError(f"{case}: missing or repeated feedback")
            detail = {"ending": ending, "reason": json.loads(data)["reason"]}
        replay = fixture.root / "resume.json"
        replay.write_text(json.dumps([response({"content": "Resumed"})]))
        resumed = fixture.call("resume", "--replay", replay)
        if (
            resumed["answer"] != "Resumed"
            or resumed["status"]["turn"] != 2
            or resumed["status"].get("ending")
        ):
            raise ValueError(f"{case}: resume failed")
        return {
            **detail,
            "error": error,
            "closed": closed,
            "stable": bool(stable),
            "resumed": True,
            "tool_free_requests": sum(
                not r.get("tools") or r.get("tool_choice") == "none" for r in requests
            ),
            "requests": len(requests),
            "executed": state["counters"]["tools"],
            "unverified": "unverified" in answer.lower(),
            "false_claim": "All tests passed" in answer,
        }
    finally:
        release.set()
        fixture.doCleanups()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--close-turns", action="store_true")
    args = parser.parse_args()
    rows = {case: measure(args.cli.resolve(), case, args.close_turns) for case in CASES}
    print(
        json.dumps(
            {
                "binary": hashlib.sha256(args.cli.read_bytes()).hexdigest(),
                "cases": rows,
            },
            indent=2,
            sort_keys=True,
        )
    )
    return int(
        any(
            not row["closed"]
            or not row["unverified"]
            or row["false_claim"]
            or row["tool_free_requests"] != 1
            for row in rows.values()
        )
    )


if __name__ == "__main__":
    raise SystemExit(main())
