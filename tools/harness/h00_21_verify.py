"""MA06. Inspect real history files independently, without a model or network."""

import hashlib
import json
import sqlite3
import subprocess
import sys
import time
from contextlib import closing, contextmanager
from pathlib import Path

from h00_19_verify import result, sha
from h00_lab import Lab, manifest
from h00_store_fixtures import NAMES, place, rows
from session_state import database, saved, verified_pack_bytes


@contextmanager
def fixture(cli, observed, name="v6"):
    with Lab() as lab:
        path = place(lab, name)
        history = path / "history.sqlite"

        def run(*args, error=None):
            p = subprocess.run(
                [cli, "agent", *args, "--json"],
                env=lab.env,
                cwd=lab.project,
                timeout=15,
                capture_output=True,
                text=True,
                check=False,
            )
            observed.update(p.stdout.encode())
            if error is not None:
                observed.update(error.encode())
                assert p.returncode > 0 and error in p.stderr, (args, p.stderr)
                return None
            assert p.returncode == 0, (args, p.stderr)
            return json.loads(p.stdout)["data"]

        yield history, run


@contextmanager
def change(path):
    with closing(sqlite3.connect(path)) as db, db:
        yield db


def rewrite(db, seq, state):
    raw = json.dumps(state).encode()
    key = hashlib.sha256(raw).hexdigest()
    db.execute("insert into state_objects values(?,?)", (key, raw))
    db.execute("update events set state=? where seq=?", (key, seq))


def generations(cli, observed):
    for name in NAMES:
        with fixture(cli, observed, name) as (path, run):
            version, events = rows(path)
            before = manifest(path.parent)
            report = run("migrate", "--dry-run")
            assert before == manifest(path.parent)
            assert (
                report["dry_run"]
                and report["from"] == version
                and report["events"] == len(events)
            )
            original = run("recall")
            assert original["tests"] and original["attachments"]
            diff = run("diff")
            assert run("migrate", "--apply")["changed"]
            backup = path.with_name(f"history-v{version}.sqlite")
            assert rows(backup) == (version, events)
            assert rows(path) == (7, events)
            assert original == run("recall") and diff == run("diff")
            with database(path) as db:
                records = list(
                    db.execute("select seq,body,digest from journal order by seq")
                )
                assert len(records) == len(events)
                kinds = set()
                for (seq, body, digest), event in zip(records, events, strict=True):
                    record = json.loads(body)
                    assert (seq, record["id"], record["parent"], record["state"]) == (
                        event[0],
                        event[0],
                        event[2],
                        event[5],
                    )
                    assert record["version"] == 1 and len(digest) == 64
                    kinds.update(c["type"] for c in record["content"])
                assert {
                    "text",
                    "attachment",
                    "tool_request",
                    "tool_result",
                    "pin_change",
                    "evidence",
                } <= kinds
                if version == 6:
                    with database(backup) as copy:
                        assert (
                            verified_pack_bytes(db, set())
                            == verified_pack_bytes(copy, set())
                            > 0
                        )
                        assert (
                            rows(path, "state_objects")[1]
                            == rows(backup, "state_objects")[1]
                        )
            before = manifest(path.parent)
            assert not run("migrate", "--apply")["changed"]
            assert before == manifest(path.parent)
            run("gc", "--apply", "--keep", "1")
            assert run("migrate")["retired"] > 0
            assert original == run("recall")
            assert saved(backup, events[-1][5])["messages"]
    return "six source fixtures, same events, tools, evidence, pins, diffs and attachments after GC"


def diagnostic(cli, observed):
    for mode, error in [
        ("future", "history format 44"),
        ("ids", "not reconstructible"),
        ("mixed", "message 1 not reconstructible"),
    ]:
        with fixture(cli, observed) as (path, run):
            with change(path) as db:
                if mode == "future":
                    db.execute("pragma user_version=44")
                else:
                    state = {"token_ids": [89, 90]}
                    if mode == "mixed":
                        state = {
                            "messages": [
                                {"role": "user", "content": "known"},
                                {"role": "assistant", "input_ids": [89]},
                            ]
                        }
                    rewrite(db, 2, state)
            before = manifest(path.parent)
            for args in [(), ("--apply",)]:
                run("migrate", *args, error=error)
                assert manifest(path.parent) == before
    return "future format, IDs alone and one missing message diagnosed without changes"


def damage(cli, observed):
    for sql, error in [
        ("update events set parent=seq where seq=3", "broken ancestry"),
        (
            "update events set data=json_set(data,'$.id','bad') where kind='tool_end'",
            "unmatched tool result",
        ),
        (
            "update state_objects set body=x'00' where key=(select state from events where seq=3)",
            "damaged state object",
        ),
        ("update heads set head=999", "invalid branch head"),
        (None, "pin status mismatch"),
    ]:
        with fixture(cli, observed) as (path, run):
            state = saved(path, rows(path)[1][1][5])
            with change(path) as db:
                if sql:
                    db.execute(sql)
                else:
                    state["book"]["entries"][0]["active"] = False
                    rewrite(db, 2, state)
            before = rows(path)
            run("pin", "never published", error=error)
            assert (
                rows(path) == before
                and rows(path.with_name("history-v6.sqlite")) == before
            )
            with database(path) as db:
                assert not db.execute(
                    "select 1 from sqlite_schema where name='journal'"
                ).fetchall()
    return (
        "bad parent, call ID, packed object, head and pin rejected before schema commit"
    )


def pending(cli, observed):
    with fixture(cli, observed) as (path, run):
        with change(path) as db:
            (seq,) = db.execute(
                "select min(seq) from events where kind='tool_start'"
            ).fetchone()
            db.execute("delete from events where seq>?", (seq,))
            db.execute("delete from heads where branch!='main'")
            db.execute("update heads set head=?", (seq,))
            db.execute("delete from reports")
        assert run("migrate", "--apply")["open_effects"] == 1
        assert run("status")["pending"]
        run("pin", "unsafe", error="unresolved effect")
        assert run("migrate")["open_effects"] == 1
        run("restore", "last")
        assert run("migrate")["open_effects"] == 0
    return "unresolved tool stays pending through import, explicit restore required"


def cached_messages(cli, observed):
    with fixture(cli, observed) as (path, run):
        with database(path) as db:
            seq, key = db.execute(
                "select seq,state from events join heads on seq=head where heads.branch='main'"
            ).fetchone()
        state = saved(path, key)
        original = state["messages"][0].copy()
        state["messages"][0].update(
            input_ids=[123],
            debug_prompt="synthetic",
            reasoning_content="private",
            authorization="unusable",
        )
        with change(path) as db:
            rewrite(db, seq, state)
        run("migrate", "--apply")
        assert run("recall")["messages"][0] == original
        run("pin", "new instruction")
        assert run("recall")["messages"][0] == original
        assert run("migrate")["events"] > seq
    return "only source message fields restored, private transport metadata excluded"


def graph(cli, observed):
    marker = "synthetic-private-marker"
    with fixture(cli, observed) as (path, run):
        first = {
            "message": 0,
            "intent": "queue",
            "instruction": marker,
            "phase": "completed",
            "after": [],
            "result": 1,
        }
        second = dict(
            first, message=1, intent="append", phase="pending", after=[0], result=None
        )
        plan = {
            "revision": 0,
            "seen": [0, 1],
            "stopped": False,
            "steps": [first, second],
        }
        with change(path) as db:
            db.executescript(
                "create table live_jobs(id integer primary key,branch,head); insert into live_jobs values (1,'main',1); create table live_plan(job,revision,body,primary key(job,revision));"
            )
            db.execute("insert into live_plan values(1,0,?)", (json.dumps(plan),))
            db.execute(
                "update events set data=json_set(data,'$.debug_prompt',?,'$.reasoning',?)",
                (marker, marker),
            )
        assert run("migrate", "--apply")["plan_revisions"] == 1
        run("pin", "password=" + marker)
        run("unpin", "password=" + marker)
        run("migrate")
        with database(path) as db:
            for table in ("journal", "journal_plans"):
                assert all(
                    marker not in row[0]
                    for row in db.execute(f"select body from {table}")
                )
            body = json.loads(
                db.execute("select body from journal_plans").fetchone()[0]
            )
            assert body["steps"][1]["after"] == [0]
            assert body["steps"][1]["phase"] == "pending"
        with change(path) as db:
            db.execute("update live_plan set body=replace(body,?,'altered')", (marker,))
        run("migrate", error="plan checksum mismatch")
        with change(path) as db:
            second["after"] = [1]
            db.execute("update live_plan set body=?", (json.dumps(plan),))
        run("migrate", error="invalid task graph")
        with change(path) as db:
            db.execute("update journal set body='{}'")
        run("recall", error="journal checksum mismatch")
    return "pending edge and revocation preserved, no free text in index, checksum and cycle checks"


if __name__ == "__main__":
    cli = Path(sys.argv[1]).resolve()
    build = sha(cli)
    for case, test in [
        ("MA06-import", generations),
        ("M43", diagnostic),
        ("MA06-rollback", damage),
        ("MA06-open", pending),
        ("MA06-plan", graph),
        ("MA06-cache", cached_messages),
    ]:
        start = time.monotonic()
        observed = hashlib.sha256()
        reason = test(cli, observed)
        result(
            start,
            case,
            "sqlite",
            build,
            reason,
            observed.digest(),
            test=test.__name__,
            seed=None,
        )
