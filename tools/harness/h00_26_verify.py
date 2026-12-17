"""MA11. Observe profile selection, text fallback and rollback with private sessions."""

import json
import shutil
import sys
import time
from contextlib import contextmanager
from pathlib import Path
from unittest.mock import patch

from h00_19_verify import result, sha
from h00_golden import session
from h00_lab import Lab, changes, net, starts
from h00_server import Handler, server
from h00_sessions import SESSIONS, call
from h00_store_fixtures import place, rows

SECRET = "MA11_private_marker"
URL = f"https://user:{SECRET}@example.invalid/v1?token={SECRET}"


class Peer(Handler):
    def route(self, request):
        h = self.server
        h.received.append((self.path, request))
        if self.path == "/v1/models":
            return self.send(json.dumps({"data": [h.model]}).encode())
        if self.path == h.missing:
            return self.send(SECRET.encode(), status=404)
        super().route(request)


@contextmanager
def worker(*replies):
    h = server(list(replies), [], listen=False)
    h.RequestHandlerClass = Peer
    h.received = []
    h.missing = None
    h.model = {"id": "unknown", "meta": {"n_ctx": 4096, "chat_protocol": "messages-v1"}}
    h.listen()
    try:
        yield h
    finally:
        h.shutdown()
        h.server_close()


def run(lab, *args, error=None, cli=None, quiet=False):
    p, log = lab.run([cli or CLI, "agent", *args, "--json"])
    assert SECRET not in p.stdout + p.stderr
    assert not net(log, "external", "name")
    if quiet:
        assert not changes(log) and len(starts(log)) == 1
    if "--offline" in args:
        assert not net(log, "loopback")
    if error:
        assert p.returncode and error in p.stderr, (args, p.returncode, p.stderr)
        return
    assert not p.returncode, (args, p.stderr)
    return json.loads(p.stdout)


def offline():
    with Lab() as lab:
        lab.env.update(HTTPS_PROXY=URL, AMD_ENGINE_MODEL=URL)
        report = run(lab, "models", "list", "--offline", quiet=True)
        assert [p["name"] for p in report["profiles"]] == ["engine", "messages"]
        for args in [
            ["models", "inspect", "--profile", "messages"],
            ["models", "calibrate"],
            ["run", "--backend", "native", "--model", "absent.gguf", "cold"],
            ["model-switch", "8090", "--apply"],
        ]:
            run(
                lab, *args, "--offline", error="No model lookup or download", quiet=True
            )
        assert not lab.sessions.exists()
        return {"network_calls": 0, "writes": 0, "refusals": 4}


def missing():
    with Lab() as lab:
        h = server([], [], listen=False)
        try:
            where = ["--port", str(h.server_port)]
            c = run(lab, "doctor", *where, quiet=True)
            assert c["engine"] is None and "No fallback" in c["problem"]
            run(lab, "models", "inspect", *where, error="No fallback", quiet=True)
            assert not lab.sessions.exists()
            return {"fallback": False, "old_contract": True}
        finally:
            h.server_close()


def remote():
    with Lab() as lab, worker("OK") as h:
        lab.env.update(HTTPS_PROXY=URL, OPENAI_BASE_URL=URL)
        h.model["meta"]["fallback"] = URL
        h.render = lambda req: "\n".join(
            m["role"] + " " + m["content"] for m in req["messages"]
        )
        port = str(h.server_port)
        run(lab, "pin", "Stay local")
        assert run(lab, "model-switch", port, "--apply")["data"]["applied"]
        assert len(h.seen) == 1
        h.received.clear()
        run(lab, "model-switch", URL, "--apply", error="model-switch PORT")
        assert not h.received
        h.missing = "/apply-template"
        run(lab, "run", "pending question", error="/apply-template")
        assert len(h.seen) == 1 and "pending question" not in str(h.received)
        recalled = run(lab, "recall")["data"]
        assert recalled["messages"][-1]["content"] == "pending question"
        assert recalled["pins"] == ["Stay local"]
        return {
            "external_calls": 0,
            "load_probes": 1,
            "task_generations": 0,
            "pending": True,
        }


def diagnostics():
    with Lab() as lab, worker(*["public"] * 6) as h:
        lab.env.update(AMD_ENGINE_MODEL=URL, API_KEY=SECRET)
        where = ["--port", str(h.server_port), "--profile", "engine"]
        h.model = {
            "id": URL,
            "meta": {
                "chat_protocol": "amd-engine-chat-v1",
                "engine": {
                    "headers": {"Authorization": SECRET},
                    "resources": {"driver": SECRET},
                    "seqs": 1,
                    "seq_ctx": 32768,
                    "chat_model": "amd-engine",
                    "capabilities": {"schema": 1, "max_output_tokens": 64},
                },
            },
        }
        for name in ["inspect", "doctor", "calibrate"]:
            c = run(lab, "models", name, *where, quiet=True)["engine"]
            assert c["adapter"] == "amd-engine-chat-v1"
            assert (
                c["performance"]["plan"]["output"]
                == c["cost"]["output_token_ceiling"]
                == 64
            )
            assert (
                c["measurement_gaps"]
                and c["capabilities"]["features"]["tools"]["enabled"]
            )
            assert (
                len(h.seen)
                == len(c["cost"]["observed_wall_ms"])
                == (6 if name == "calibrate" else 0)
            )
        assert all("tools" not in r and "metadata" not in r for r in h.seen)
        h.model["meta"]["engine"]["ngram"] = {"primary_sha256": "a" * 64}
        c = run(lab, "models", "inspect", *where, quiet=True)["engine"]
        tools = c["capabilities"]["features"]["tools"]
        assert (
            c["text_only"]
            and not tools["enabled"]
            and "unregistered" in tools["reason"]
        )
        run(
            lab,
            "models",
            "inspect",
            *where,
            "--adapter",
            "engine",
            error="choose either",
            quiet=True,
        )
        run(
            lab,
            "models",
            "doctor",
            "--port",
            where[1],
            "--profile",
            "messages",
            error="conflicts",
            quiet=True,
        )
        assert not lab.sessions.exists()
        return {"generations": 6, "secret_leaks": 0, "unknown_digest": tools["reason"]}


def text_only():
    with Lab() as lab, worker("answer", [call("run_check")]) as h:
        where = ["--port", str(h.server_port)]
        c = run(lab, "models", "inspect", *where, quiet=True)["engine"]
        assert c["text_only"] and c["adapter"] == "messages-v1"
        f = c["capabilities"]["features"]
        assert not any(
            f[k]["enabled"] for k in ["fork", "speculation", "images", "tools"]
        )
        assert f["system"]["backend"]["source"] == "template probe"
        assert (
            run(lab, "run", *where, "--profile", "messages", "hello")["data"]["answer"]
            == "answer"
        )
        assert h.seen[0]["messages"][0]["role"] == "system"
        assert not {"metadata", "tools"} & h.seen[0].keys()
        run(lab, "run", *where, "--mode", "isolated-edit", "edit", error="text-only")
        assert run(lab, "recall")["data"]["messages"][-1]["content"] == "edit"
        run(lab, "run", *where, "--session", "fake", "unexpected", error="text-only")
        for mode in ["legacy", "shadow"]:
            run(
                lab,
                "models",
                "inspect",
                *where,
                "--render",
                mode,
                error="engine protocol",
            )
        h.render = lambda req: " ".join(m["content"] for m in req["messages"])
        run(lab, "models", "inspect", *where, error="system and user roles")
        del h.model["meta"]["chat_protocol"]
        run(lab, "models", "inspect", *where, error="unknown chat format")
        h.missing = "/tokenize"
        h.render = lambda req: json.dumps(req["messages"])
        run(
            lab, "models", "inspect", *where, "--profile", "messages", error="/tokenize"
        )
        assert len(h.seen) == 2
        return {
            "text_answers": 1,
            "rejected_calls": 1,
            "edits": 0,
            "role_collapse": "refused",
        }


def render():
    name = "edit-and-check"
    options, lines, replies = SESSIONS[name]
    outputs = []
    for mode in ["legacy", "shadow", "adapter"]:
        case = ([*options, "--render", mode], lines, replies)
        with patch.dict(SESSIONS, {name: case}):
            data = session(CLI, name, None)
        assert data["exit"] == 0 and data["project_unchanged"]
        assert data["tools"] == ["read_range", "apply_patch", "run_check"]
        assert len(data["requests"]) == 4
        outputs.append(data["requests"])
    assert outputs[0] == outputs[1] == outputs[2]
    return {"modes": 3, "requests_each": 4, "edits_each": 1, "checks_each": 1}


def rollback():
    with Lab() as lab:
        path = place(lab, "v6") / "history.sqlite"
        old = run(lab, "recall", cli=OLD)["data"]
        assert run(lab, "migrate", "--apply")["data"]["from"] == 6
        assert run(lab, "recall")["data"] == old
        assert rows(path)[0] == 7
        run(lab, "recall", cli=OLD, error="newer")
        path.rename(path.with_name("history-new.sqlite"))
        shutil.copyfile(path.with_name("history-v6.sqlite"), path)
        assert rows(path)[0] == 6 and run(lab, "recall", cli=OLD)["data"] == old
        return {"versions": [6, 7, 6], "old_build": sha(OLD)}


if __name__ == "__main__":
    CLI, OLD = (Path(arg).resolve() for arg in sys.argv[1:])
    for case, test in [
        ("M48", offline),
        ("M44", remote),
        ("MA11-missing", missing),
        ("MA11-diagnostics", diagnostics),
        ("MA11-text", text_only),
        ("MA11-shadow", render),
        ("MA11-rollback", rollback),
    ]:
        start = time.monotonic()
        observed = test()
        result(
            start,
            case,
            "local fixture",
            sha(CLI),
            test.__name__,
            json.dumps(observed).encode(),
            test=test.__name__,
            **observed,
        )
