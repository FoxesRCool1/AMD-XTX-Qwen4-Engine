"""One real session across native, messages and engine. No prompt or log export."""

import argparse
import contextlib
import json
import sqlite3
import subprocess
import sys
import time
from pathlib import Path

import h00_card
from h00_19_verify import sha
from h00_25_models import MODEL, ROOM, Server, cpu_worker, digest, ready, until, vram
from h00_25_verify import worker
from h00_28_transport import COMMON, chat, observe
from h00_lab import Lab, net, starts
from h00_work_project import edits
from session_state import read_object, saved

PINS = ["The project codename is MAPLE.", "The release color is AMBER."]
OLD, NEW = "x = 1\n", "x = 2\n"
EDIT = (
    "Read app.py with read_range and use apply_patch to replace x = 1 with x = 2. "
    "Keep the final newline. Do not run checks. After the patch reply only Edited."
)
APPEND = "From the pins, reply only with the project codename in uppercase. No tools."
RESTART = "From the pins, reply only with the release color in uppercase. No tools."
BACK = "Reply only with the project codename from the pins. No tools."


def events(db):
    return [
        (seq, kind, json.loads(data))
        for seq, kind, data in db.execute(
            "select seq,kind,data from events order by seq"
        )
    ]


def head(db, path):
    (key,) = db.execute("select state from events order by seq desc limit 1").fetchone()
    return saved(path, key)


def plans(db):
    return [
        json.loads(body)
        for (body,) in db.execute(
            "select body from live_plan where job=(select max(job) from live_plan) order by revision"
        )
    ]


def command(lab, cli, *args, trace=False):
    argv = [cli, "agent", *args, "--json"]
    if trace:
        p, records = lab.run(argv)
        assert not net(records, "external", "name")
    else:
        p = subprocess.run(
            argv,
            env=lab.env | {"AMD_ENGINE_MODEL": str(MODEL)},
            cwd=lab.project,
            capture_output=True,
            text=True,
            timeout=150,
            check=False,
        )
        records = []
    assert not p.returncode, p.stderr[-500:]
    return json.loads(p.stdout)["data"], records


def prepare(lab, cli, native, source):
    lab.repository()
    app = lab.project / "app.py"
    app.write_text(OLD)
    (lab.project / "test_app.py").write_text(
        "import unittest\nfrom app import x\nclass Test(unittest.TestCase):\n def test_value(self): self.assertEqual(x, 2)\n"
    )
    for pin in PINS:
        command(lab, cli, "pin", pin)
    command(lab, native, "run", "--mode", "isolated-edit", *source, *COMMON, EDIT)
    assert sha(app) == digest(OLD)
    check, records = command(lab, cli, "check", "--check", "python", trace=True)
    tested = sum(
        "unittest" in e["argv"] and e["argv"][0].endswith("python3")
        for e in starts(records)
    )
    assert tested == 1 and check["passed"] and check["valid"], (tested, check)
    return app, check, tested


def switch(c, obs, db, path):
    selection = f"/model-switch {obs.server_port} messages"
    for _ in range(6):
        if not any(m["role"] == "tool" for m in head(db, path)["messages"]):
            break
        c.ask("/compact")
    assert not any(m["role"] == "tool" for m in head(db, path)["messages"])
    assert not c.ask(selection)["applied"]
    assert not obs.calls and set(obs.paths) <= {
        "/health",
        "/v1/models",
        "/apply-template",
        "/tokenize",
    }
    c.send(selection + " --apply")
    assert obs.arrived.wait(30), "no target probe"
    try:
        c.send("/append " + APPEND)
        assert c.receive("pending")["id"] == 1
        pending = plans(db)[-1]
        assert pending["steps"][1]["phase"] == "pending" and APPEND in str(pending)
        assert not any(k == "model_switch" for _, k, _ in events(db))
    finally:
        obs.release.set()
    out = c.receive()
    assert out["answer"].strip() == "MAPLE", out["answer"][:70]
    assert len(obs.calls) == 2
    assert [s["phase"] for s in plans(db)[-1]["steps"]] == ["completed", "completed"]
    return pending["revision"], out["answer"].strip()


def audit(db, path, app, check):
    assert db.execute("pragma integrity_check").fetchall() == [("ok",)]
    rows = events(db)
    assert [r[0] for r in rows] == [
        x for (x,) in db.execute("select seq from journal order by seq")
    ]
    begin = [r for r in rows if r[1] == "tool_start"]
    end = [r for r in rows if r[1] == "tool_end"]
    assert [r[2]["name"] for r in begin] == ["read_range", "apply_patch"]
    assert len(end) == 2
    ids = [r[2]["call_id"] for r in begin]
    assert len(set(ids)) == 2 and ids == [r[2]["call_id"] for r in end]
    assert end[-1][2]["output"]["version"] == digest(NEW)
    state = head(db, path)
    assert state["tree"]["app.py"] == digest(NEW) and app.read_text() == OLD
    assert (
        len(state["tests"]) == 1 and state["tests"][0]["snapshot"] == check["snapshot"]
    )
    assert state["pins"] == PINS
    assert (
        sum(m["role"] == "user" and APPEND in m["content"] for m in state["messages"])
        == 1
    )
    archives = [
        read_object(path, db, d["archive"]) for _, k, d in rows if k == "compact"
    ]
    assert any(
        [m.get("name") for m in a if m["role"] == "tool"]
        == ["read_range", "apply_patch"]
        for a in archives
    )
    return {
        "tool_ids_sha256": digest(json.dumps(ids)),
        "tools": len(ids),
        "archives": len(archives),
        "events_before_apply": len(rows),
        "pins": state["pins"],
        "snapshot": check["snapshot"],
    }


@contextlib.contextmanager
def cpu(lab, args):
    if args.fixture:
        with worker("OK", "MAPLE", "AMBER") as local:
            local.identity = "text"
            local.render = lambda req: "\n".join(
                m["role"] + ":" + m["content"] for m in req["messages"]
            )
            local.window = 4096
            yield local.server_port
    else:
        with cpu_worker(lab, args.cpu, args.gguf) as port:
            yield port


@contextlib.contextmanager
def returned(lab, args):
    if args.fixture:
        with worker("OK", "MAPLE") as local:
            yield local.server_port
    else:
        ready(MODEL)
        with Server(
            lab, args.server, MODEL, options=("--offline",), ctx=65536
        ) as local:
            yield local.port


def run(lab, args):
    if not __debug__:
        raise RuntimeError("The verification runner requires assertions")
    start = time.time()
    cli = args.cli
    native = cli if args.fixture else args.native
    if not args.fixture:
        ready(MODEL)
        before = vram()
        print("starting native edit", file=sys.stderr)
    memory = {}
    with contextlib.ExitStack() as stack:
        if args.fixture:
            first = stack.enter_context(
                worker(*edits({"app.py": ("x = 1", "x = 2")}), "READY")
            )
            source = ["--port", str(first.server_port)]
        else:
            source = [
                "--backend",
                "native",
                "--ctx",
                "65536",
                "--kv",
                "q8",
                "--effort",
                "off",
            ]
        app, check, tested = prepare(lab, cli, native, source)
        (path,) = lab.sessions.rglob("history.sqlite")
        db = stack.enter_context(contextlib.closing(sqlite3.connect(path)))
        git = lab.git_state()
        with chat(lab, native, source) as c:
            assert c.ask("Reply only READY without tools.")["answer"].strip() == "READY"
            loaded = None if args.fixture else vram()
            assert args.fixture or loaded > before + 12000
            print("native ready, starting transfer", file=sys.stderr)
            with cpu(lab, args) as port, observe(port, True) as obs:
                revision, appended = switch(c, obs, db, path)
                assert args.fixture or until(lambda: vram() < before + ROOM, 15)
                if not args.fixture:
                    memory.update(before=before, native=loaded, cpu=vram())
                saved_plan = plans(db)
                c.send("/quit")
                assert c.proc.wait(30) == 0
                # A new client gets no port or adapter hint.
                answer, _ = command(lab, cli, "run", *COMMON, RESTART)
                assert answer["answer"].strip() == "AMBER" and len(obs.calls) == 3
                assert all(not call.get("tools") for call in obs.calls)
                assert all(pin in str(obs.calls[1]["messages"]) for pin in PINS)
                assert APPEND in str(obs.calls[1]["messages"][-1])
                assert RESTART in str(obs.calls[2]["messages"][-1])
                assert all(pin in str(obs.calls[2]["messages"]) for pin in PINS)
                assert all(
                    m["role"] != "tool" for call in obs.calls for m in call["messages"]
                )
                assert plans(db) == saved_plan
        assert args.fixture or not h00_card.kernel(start)
        print("client restart verified, returning to 35B", file=sys.stderr)
        with returned(lab, args) as port, observe(port) as again:
            back, _ = command(
                lab,
                cli,
                "model-switch",
                str(again.server_port),
                "engine",
                "--apply",
                "--per-call",
                "256",
            )
            assert back["applied"]
            if not args.fixture:
                memory["http"] = vram()
                assert memory["http"] > before + 12000
            last, _ = command(lab, cli, "run", "--effort", "off", *COMMON, BACK)
            assert last["answer"].strip() == "MAPLE" and len(again.calls) == 2
            assert all(pin in str(again.calls[-1]["messages"]) for pin in PINS)
            assert plans(db) == saved_plan
            proof = audit(db, path, app, check)
            switches = [
                (seq, d["target"]) for seq, k, d in events(db) if k == "model_switch"
            ]
            assert [(s["adapter"], s["port"]) for _, s in switches] == [
                ("messages", obs.server_port),
                ("engine", again.server_port),
            ]
            assert switches[-1][0] == back["epoch"]
            assert lab.git_state() == git
            _, records = command(lab, cli, "apply", "app.py", trace=True)
            placed = sum(
                r.get("call") in ("rename", "renameat", "renameat2")
                and str(app) in r.get("paths", [])
                for r in records
            )
            assert placed == 1, [r for r in records if "rename" in r.get("call", "")][
                -4:
            ]
            assert sha(app) == digest(NEW)
            assert sum(k == "applied" for _, k, _ in events(db)) == 1
            verification, _ = command(lab, cli, "migrate", "--dry-run")
            assert verification["open_effects"] == 0
            assert lab.git_state() == git
            assert db.execute("pragma integrity_check").fetchall() == [("ok",)]
            journal = db.execute("select count(*) from journal").fetchone()[0]
            assert journal == len(events(db))
        assert args.fixture or (
            until(lambda: vram() < before + ROOM, 15) and not h00_card.kernel(start)
        )
        if not args.fixture:
            memory["after"] = vram()
    return dict(
        case="step28",
        status="PASS",
        fixture=args.fixture,
        seed=11,
        cli=sha(cli),
        source=sha(native),
        model_path=["fixture"]
        if args.fixture
        else [
            "Qwen4 35B native Q8 65536",
            "Qwen3.8 27B messages CPU 4096",
            "Qwen4 35B HTTP Q8 65536",
        ],
        epochs=[n for n, _ in switches],
        pending_revision=revision,
        checks=tested,
        calls={"cpu": len(obs.calls), "return": len(again.calls)},
        answers=[appended, answer["answer"].strip(), last["answer"].strip()],
        applied=placed,
        final_journal_entries=journal,
        open_effects=verification["open_effects"],
        vram_mib=memory,
        server=None if args.fixture else sha(args.server),
        cpu_server=None if args.fixture else sha(args.cpu),
        before=digest(OLD),
        after=sha(app),
        elapsed_ms=round((time.time() - start) * 1000),
        **proof,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--fixture", action="store_true")
    parser.add_argument(
        "--cli", type=Path, default=Path("target/step27/bin/crimson").resolve()
    )
    parser.add_argument(
        "--native", type=Path, default=Path("target/step26/native").resolve()
    )
    parser.add_argument(
        "--server",
        type=Path,
        default=Path("target/step27/bin/crimson-server").resolve(),
    )
    parser.add_argument(
        "--cpu",
        type=Path,
        default=Path.home() / "llama.cpp-qwen4/build/bin/llama-server",
    )
    parser.add_argument(
        "--gguf",
        type=Path,
        default=Path.home() / "Downloads/Qwen3.8-27B-UD-Q4_K_M.gguf",
    )
    args = parser.parse_args()
    with Lab() as private:
        print(json.dumps(run(private, args)))
