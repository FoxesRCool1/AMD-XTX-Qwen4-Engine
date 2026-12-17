"""MA08. One journal, two local formats. No weights or external services."""

import argparse
import base64
import hashlib
import json
import os
import sqlite3
import subprocess
import time
from contextlib import closing, contextmanager
from pathlib import Path

from h00_19_verify import result, sha
from h00_lab import Lab
from h00_server import Handler, server, whole
from h00_sessions import APP, TEST, call


class Profile(Handler):
    def do_GET(self):
        if self.path != "/v1/models":
            return super().do_GET()
        meta = (
            {
                "n_ctx": 32768,
                "chat_protocol": "messages-v1",
                "capabilities": {"schema": 1, "streaming": False},
            }
            if self.server.generic
            else {
                "chat_protocol": "amd-engine-chat-v1",
                "engine": {"seq_ctx": 32768, "seqs": 1},
            }
        )
        if getattr(self.server, "vision", False):
            meta["engine"]["mmproj"] = True
        self.send(
            json.dumps(
                {
                    "data": [
                        {
                            "id": "second" if self.server.generic else "first",
                            "meta": meta,
                        }
                    ]
                }
            ).encode()
        )

    def route(self, request):
        if (
            self.path == "/v1/chat/completions"
            and getattr(self.server, "first_completion", None) is None
        ):
            self.server.first_completion = time.monotonic()
        if self.path == "/tokenize" and self.server.generic:
            return self.send(
                json.dumps({"tokens": list(map(ord, request["content"]))}).encode()
            )
        if self.path == "/v1/chat/completions" and self.server.generic:
            self.server.seen.append(request)
            reply = self.server.answer(request)
            n = len(self.server.render(request))
            return self.send(
                whole(
                    reply,
                    "stop",
                    {"prompt_tokens": n, "completion_tokens": 1, "total_tokens": n + 1},
                )
            )
        return super().route(request)


@contextmanager
def worker(generic):
    def render(req):
        if generic:
            return "\n".join(f"{m['role']}|{m['content']}" for m in req["messages"])
        return json.dumps([req["messages"], req.get("tools")], ensure_ascii=False)

    with server([], [], listen=False, render=render) as http:
        http.generic = generic
        http.RequestHandlerClass = Profile
        http.answer = lambda _: "ok"
        http.listen()
        try:
            yield http
        finally:
            http.shutdown()


def chat(cli, lab, lines, *args, stream=False):
    done = subprocess.run(
        [
            cli,
            "agent",
            "chat",
            "--json",
            *([] if stream else ["--non-stream"]),
            "--per-call",
            "128",
            *args,
        ],
        cwd=lab.project,
        env=lab.env,
        input="\n".join(lines) + "\n",
        text=True,
        capture_output=True,
        timeout=45,
        check=True,
    )
    rows = [json.loads(line) for line in done.stdout.splitlines()]
    assert len(rows) == len(lines), done.stderr
    return rows


def pins(cli, lab):
    rules = {f"K{i:02}": f"R{i:02}ü" for i in range(20)}
    commands = [
        f"/pin-id k{i} e{i} {key} gives {answer}"
        for i, (key, answer) in enumerate(rules.items())
    ]
    answers = []
    reductions = []
    cold = []
    rebuild = []

    def respond(req):
        assert req["messages"][0]["role"] == "system"
        assert " gives " not in req["messages"][0]["content"]
        users = [m["content"] for m in req["messages"] if m["role"] == "user"]
        query = users[-1].splitlines()[0]
        if query not in rules:
            return "ü" * 1600 + "\nDecision: keep amber.\n" + "世" * 400
        # Derive the answer from the last authoritative user frame only.
        frame = next(t for t in reversed(users) if "[User pins v" in t)
        active = json.loads(
            frame.rsplit("[User pins v", 1)[1]
            .split("\n", 1)[1]
            .split("\n[End user pins]")[0]
        )["active"]
        matches = [
            e["text"].split()[-1]
            for e in active
            if e["text"].startswith(query + " gives ")
        ]
        return matches[-1] if matches else "UNKNOWN"

    with worker(False) as a, worker(True) as b:
        a.replies = [respond] * 200
        b.answer = respond
        for stage in range(1, 6):
            h = a if stage <= 3 else b
            args = ["--port", str(h.server_port)]
            start = time.monotonic()
            h.first_completion = None
            rows = chat(
                cli,
                lab,
                [*commands, f"Discardable turn {stage}", "Continue.", "/compact"],
                *args,
            )
            rebuild.append(round((h.first_completion - start) * 1000, 3))
            cold.append(round((time.monotonic() - start) * 1000, 3))
            commands = []
            summary = rows[-1]["data"]["last"]
            assert summary["before"] > summary["after"] and summary["archive"]
            reductions.append([summary["before"], summary["after"]])
            checkpoint = rows[-1]["commit"]
            queries = [
                line for key in rules for line in (f"/restore {checkpoint}", key)
            ]
            rows = chat(
                cli, lab, [*queries, f"/restore {checkpoint}", "/recall compact"], *args
            )
            assert all("data" in r for r in rows), rows[-1]
            assert "ü" * 1600 in str(rows[-1]["data"]["messages"])
            for index, value in enumerate(rules.values()):
                actual = rows[index * 2 + 1]["data"]["answer"]
                assert actual == value, (index, actual)
                answers.append(actual)
        removed = chat(
            cli, lab, ["/unpin-id k7 revoke", "Update.", "K07", "K08"], *args
        )
        assert [x["data"]["answer"] for x in removed[-2:]] == ["UNKNOWN", rules["K08"]]
        assert all("tools" not in r and r["model"] == "second" for r in b.seen)
        assert all("Decision: keep amber." in str(r["messages"]) for r in b.seen)
        with closing(sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))) as db:
            assert (
                db.execute(
                    "select count(*) from events where kind='compact'"
                ).fetchone()[0]
                == 5
            )
    return (
        "100 exact pin probes, switch after reduction three, independent revocation",
        answers,
        {
            "reductions": reductions,
            "reopen_and_compact_ms": cold,
            "cold_to_first_request_ms": rebuild,
        },
    )


def image(cli, lab):
    source = lab.root / "pixel.png"
    source.write_bytes(
        base64.b64decode(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
        )
    )
    key = sha(source)
    with worker(False) as vision, worker(True) as http:
        vision.vision = True
        vision.replies = ["Received."]
        first = chat(
            cli,
            lab,
            [f"/attach {source}", "Keep this image."],
            "--port",
            str(vision.server_port),
        )
        assert first[-1].get("data", {}).get("answer") == "Received.", first
        assert len(vision.seen) == 1
        assert "data:image/png;base64," in str(vision.seen[0]["messages"])
        rows = chat(
            cli,
            lab,
            ["Describe the image", "/recall"],
            "--port",
            str(http.server_port),
        )
        assert not http.seen and key in rows[0]["error"], rows
        item = rows[-1]["data"]["attachments"][0]
        assert item["id"] == key and item["mime"] == "image/png"
        assert sha(next(lab.sessions.rglob(key))) == key
    return (
        "original image retained, no text-only generation",
        item,
        {"vision_requests": 1, "text_requests": 0},
    )


def actions(cli, lab):
    lab.repository()
    (lab.project / "app.py").write_text(APP)
    (lab.project / "test_app.py").write_text(TEST)
    git = lab.git_state()
    script = [
        [call("read_range", path="app.py")],
        [
            call(
                "apply_patch",
                path="app.py",
                version=hashlib.sha256(APP.encode()).hexdigest(),
                old="a - b",
                new="a + b",
            )
        ],
        [call("git_diff")],
        [call("run_check")],
        "done",
    ]
    path = lab.root / "script.json"
    path.write_bytes(
        b"["
        + b",".join(
            whole(
                [dict(c, id=f"t{i}") for c in r] if isinstance(r, list) else r,
                "tool_calls" if isinstance(r, list) else "stop",
                {"completion_tokens": 20},
            )
            for i, r in enumerate(script)
        )
        + b"]"
    )
    records = []
    with worker(False) as http:
        http.replies = script
        for name, flags in [
            ("fixture", ["--replay", str(path)]),
            ("local", ["--port", str(http.server_port)]),
        ]:
            rows = chat(
                cli,
                lab,
                ["Repair add and verify.", "/diff", "/recall"],
                "--diagnostics",
                "--session",
                name,
                "--mode",
                "isolated-edit",
                "--check",
                "python",
                *flags,
                stream=name == "local",
            )
            assert rows[0]["data"]["answer"] == "done", rows[0]
            assert (
                git == lab.git_state() and (lab.project / "app.py").read_text() == APP
            )
            with closing(
                sqlite3.connect(next(lab.sessions.rglob(f"{name}/history.sqlite")))
            ) as db:
                events = [
                    (k, json.loads(d))
                    for k, d in db.execute("select kind,data from events order by seq")
                ]
            assert [v["name"] for k, v in events if k == "tool_start"] == [
                "read_range",
                "apply_patch",
                "git_diff",
                "run_check",
            ]
            outputs = [v["output"] for k, v in events if k == "tool_end"]
            assert (
                outputs[-1]["passed"]
                and outputs[1]["version"]
                == hashlib.sha256(APP.replace("a - b", "a + b").encode()).hexdigest()
            )
            evals = [v["evaluation"] for k, v in events if k == "request"]
            assert len(evals) == 5 and all(e["schema_delta"] > 0 for e in evals)
            records.append(
                [rows[1]["data"], outputs[1]["version"], outputs[2]["preview"]]
            )
        assert len(http.seen) == 5 and all(r["stream"] for r in http.seen)
        assert records[0] == records[1]
    return (
        "Replay and HTTP agree on patch, Git diff and passing test",
        records,
        {"evaluation": evals},
    )


def main(cli):
    build = sha(cli)
    for case, profile, test in [
        ("M21", "engine+messages", pins),
        ("M23", "messages", image),
        ("H03/H06", "replay+http", actions),
    ]:
        if test is actions and os.getenv("CLI_HTTP_ONLY"):
            print(
                json.dumps({"case": case, "status": "SKIP", "reason": "requires bwrap"})
            )
            continue
        start = time.monotonic()
        with Lab() as lab:
            reason, data, extra = test(cli, lab)
            result(
                start,
                case,
                profile,
                build,
                reason,
                json.dumps(data).encode(),
                test=test.__name__,
                seed=11,
                **extra,
            )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    main(parser.parse_args().cli.resolve())
