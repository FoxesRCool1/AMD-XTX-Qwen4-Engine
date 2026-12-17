"""Reopen a compacted session with a different template and tokenizer on loopback."""

import json
import subprocess
import sys
import time
from pathlib import Path

from h00_19_verify import result, sha
from h00_lab import Lab
from h00_server import Handler, server, whole
from session_state import database, saved


class Target(Handler):
    def route(self, request):
        h = self.server
        if self.path == "/tokenize":
            h.count = len(request["content"])
            return self.send(json.dumps({"tokens": [31] * h.count}).encode())
        if self.path == "/v1/chat/completions":
            h.seen.append(request)
            used = {
                "prompt_tokens": h.count,
                "completion_tokens": 1,
                "total_tokens": h.count + 1,
            }
            return self.send(whole("continued", "stop", used))
        return super().route(request)


def check(old, cli):
    start = time.monotonic()
    with Lab() as lab:

        def run(binary, *args, lines="", live=False):
            done = subprocess.run(
                [binary, "agent", *args, "--json", "--non-stream"],
                cwd=lab.project,
                env=lab.env | ({"AMD_H20_LIVE": "explicit"} if live else {}),
                input=lines,
                text=True,
                capture_output=True,
                timeout=15,
                check=False,
            )
            assert done.returncode == 0, done.stderr
            return [json.loads(v) for v in done.stdout.splitlines()]

        note = lab.root / "note.md"
        note.write_text("original attachment")
        decision = "Decision: use cobalt."
        answer = "begin\n" + "x" * 1500 + "\n" + decision + "\n" + "y" * 1500
        source = server([answer, "done"], [])
        try:
            lines = [
                "/pin-id keep e1 keep tests",
                "/pin-id gone e2 old rule",
                f"/attach {note}",
                "Grüße",
                "/unpin-id gone e3",
                "a follow-up",
                "/compact",
            ]
            output = run(
                old,
                "chat",
                "--port",
                str(source.server_port),
                lines="\n".join(lines) + "\n",
            )
            assert len(output) == len(lines) and all("data" in r for r in output), (
                output
            )
        finally:
            source.shutdown()
            source.server_close()
        note.unlink()
        (path,) = lab.sessions.rglob("history.sqlite")
        before = run(old, "recall")[0]["data"]
        assert before["pins"] == ["keep tests"] and before["pin_table"]["revision"] == 3
        archive = run(old, "recall", "compact")[0]["data"]
        assert (
            archive["messages"][1]["content"] == answer
            and before["messages"][1]["content"] != answer
        )
        assert run(cli, "migrate", "--apply")[0]["data"]["from"] == 6
        assert run(cli, "recall")[0]["data"] == before
        assert run(cli, "recall", "compact")[0]["data"] == archive
        target = server(
            [],
            [],
            listen=False,
            render=lambda req: (
                "SECOND " + json.dumps(req["messages"], ensure_ascii=False)
            ),
        )
        target.RequestHandlerClass = Target
        target.listen()
        try:
            for task in ("continue", "again"):
                run(
                    cli,
                    "chat",
                    "--events",
                    "--port",
                    str(target.server_port),
                    lines=task + "\n",
                    live=True,
                )
            assert len(target.seen) == 2, len(target.seen)
            text = json.dumps(target.seen[0]["messages"], ensure_ascii=False)
            for fragment in (
                "Grüße",
                decision,
                "keep tests",
                "original attachment",
                "continue",
            ):
                assert fragment in text, fragment
            assert run(cli, "context")[0]["data"]["input"] == target.count
        finally:
            target.shutdown()
            target.server_close()
        report = run(cli, "migrate")[0]["data"]
        assert report["plan_revisions"] >= 4, report
        with database(path) as db:
            journal = [
                json.loads(row[0])
                for row in db.execute("select body from journal order by seq")
            ]
            assert (
                sum(c["type"] == "model_change" for r in journal for c in r["content"])
                == 1
            )
            assert any(
                r["job"] == 1 and r["plan_revision"] == 0 and r["role"] == "user"
                for r in journal
            )
            assert any(
                c["type"] == "memory" and c["excerpts"] > 0
                for r in journal
                for c in r["content"]
            )
            (root,) = db.execute(
                "select state from events where kind='request' order by seq desc limit 1"
            ).fetchone()
            assert saved(path, root)["binding"]
        result(
            start,
            "MA06-reopen",
            "loopback",
            sha(cli),
            "new rendering and count, one binding change, archived source and plan verified",
            json.dumps(
                [r["messages"] for r in target.seen], ensure_ascii=False
            ).encode(),
            test="reopen",
            seed=11,
            prior=sha(old),
            **report,
        )


if __name__ == "__main__":
    check(*(Path(arg).resolve() for arg in sys.argv[1:]))
