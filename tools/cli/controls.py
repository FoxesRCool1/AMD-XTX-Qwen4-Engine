"""Model-free public CLI checks. Each group has a fresh project and session."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
from terminal import BIN


def chat(root, flags, replies):
    project = root / "project"
    project.mkdir()
    (project / "a b.txt").write_text("sample")
    replay = root / "replay"
    replay.write_text(json.dumps(replies))
    env = dict(os.environ, HOME=str(root), AMD_AGENT_HOME=str(root / "state"))
    return subprocess.Popen([BIN, "agent", "chat", "--replay", replay, "--workspace", project,
                             *flags], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            text=True, env=env)


def step(p, text, error=None):
    p.stdin.write(text + "\n")
    p.stdin.flush()
    result = json.loads(p.stdout.readline())
    assert result["schema"] == 1
    if error:
        assert error in result.get("error", ""), result
        return
    assert "data" in result, result
    return result["data"]


def reply(message, finish="stop"):
    return {"choices": [{"message": message, "finish_reason": finish}],
            "usage": {"completion_tokens": 1}}


def controls(root):
    with chat(root, ["--json"], []) as p:
        def line(s, error=None):
            return step(p, s, error)

        init = line("Welche Einstellungen sind aktiv?")
        assert init["revision"] == 0
        assert line("Wie würde ich den Swarm einschalten?")["help"]
        assert line("/engine") == init
        line("/effort invalid", "bad effort")
        line("/engine context=256k effort=low", "capacity")
        assert line("/engine") == init
        plan = line("/engine plan effort=low")["confirm"]
        line("/snapshot")
        line(plan, "stale")
        assert line("/engine") == init
        plan = line("/profile instant")["confirm"]
        change = line(plan)
        assert change == line(plan) and change["revision"] == 1
        assert change["next_request"]["window"] == 32768
        assert line("/engine undo")["next_request"] == init["settings"]
        assert line("Mach 64k und Effort low.")["next_request"]["window"] == 65536
        assert line("Setz den Kontext runter.")["next_request"]["window"] == 32768
        assert line("/rename Demo")["title"] == "Demo"
        assert line("/sessions Demo")["sessions"][0]["title"] == "Demo"
        item = line("/attach @a b.txt")
        assert item["size"] == 6 and item["lines"] == 1
        line("/detach " + item["id"])
        line("/attach @../outside", "not in project")
        assert line("/new another")["session"] == "another"
        assert line("/engine")["revision"] == 0
        assert line("/session default")["session"] == "default"
        assert line("/clear")["active_context"] == "cleared"
        assert not line("/status")["current"]
        p.stdin.close()
        assert p.wait(timeout=3) == 0


def undo(root):
    patch = {"path": "new.txt", "version": "new", "old": "", "new": "agent"}
    call = {"id": "p", "function": {"name": "apply_patch", "arguments": json.dumps(patch)}}
    with chat(root, ["--json", "--mode", "isolated-edit"],
              [reply({"tool_calls": [call]}, "tool_calls"), reply({"content": "OK"})]) as p:
        assert step(p, "add file")["status"]["changed"]
        item, = step(p, "/context results")["results"]
        assert item["name"] == "apply_patch"
        assert step(p, "/context omit " + item["key"])["restore"]
        step(p, "/context omit " + item["key"], "stale")
        preview = step(p, "/undo")
        assert preview["paths"] == ["new.txt"]
        step(p, "/snapshot")
        step(p, preview["confirm"], "stale")
        preview = step(p, "/undo")
        path = root / "project" / "new.txt"
        path.write_text("external")
        step(p, preview["confirm"], "conflict")
        assert path.read_text() == "external"
        path.unlink()
        assert not step(p, preview["confirm"])["checkout_written"]
        assert not step(p, "/status")["changed"]
        p.stdin.close()
        assert p.wait(timeout=3) == 0


def events(root):
    with chat(root, ["--events", "--tui"], [reply({"content": "OK", "reasoning_content": "hidden"})]) as p:
        data, _ = p.communicate("hello\n/effort invalid\n/status\n/quit\n", timeout=5)
        assert not p.returncode and "hidden" not in data and "\x1b" not in data
        rows = [json.loads(s) for s in data.splitlines()]
        assert [r["event"] for r in rows] == ["request", "text", "usage", "result", "error", "result"], rows
        for seq, row in enumerate(rows, 1):
            assert row["schema"] == 1 and row["seq"] == seq
            assert row["session"] == rows[0]["session"]
            assert {"branch", "revision", "turn", "request"} <= row.keys()


def streaming(root):
    recording = json.loads(Path(__file__).with_name("recording.json").read_text())

    def run(folder, message):
        folder.mkdir()
        with chat(folder, ["--events"], recording) as p:
            text, _ = p.communicate(message + "\n/quit\n", timeout=5)
            return [json.loads(line) for line in text.splitlines()]

    first = run(root / "a", "demo")
    second = run(root / "b", "demo")
    assert [row["event"] for row in first] == ["request", "text", "text", "usage", "result"]
    assert [r["data"] for r in first[:-1]] == [r["data"] for r in second[:-1]]
    assert first[0]["data"]["window"] == 32768
    assert first[1]["data"] + first[2]["data"] == "Recorded answer."
    usage = first[3]["data"]
    assert usage["source"] == "replay" and usage["decode"] == 247
    assert usage["visible_ms"] == 150 and usage["wall_ms"] == 4300
    assert "unexpected replay input" in run(root / "c", "wrong")[-1]["error"]
    recording["replies"][0]["frames"].pop()
    assert "truncated stream" in run(root / "d", "demo")[-1]["error"]


if __name__ == "__main__":
    for test in [controls, undo, events, streaming]:
        with tempfile.TemporaryDirectory() as path:
            test(Path(path))
            print("PASS", test.__name__)
