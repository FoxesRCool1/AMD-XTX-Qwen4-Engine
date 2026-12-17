#!/usr/bin/env python3
"""Sessions written by real older clients, for the upgrade tests of todo/2026-12-16-h00.md (step 07).

  python3 -B tools/harness/h00_store_fixtures.py CLI NAME      records one, only needed for a new format

CLI is `amd-engine` of the old commit. The files in fixtures/h00-sessions came from 936246a (v2), 67ce87a (v3),
15c0d39 (v4), e57b2b8 (v4-pins: format 4 with the pin book of H20), 8a77ee4 (v5) and the step 20 CLI (v6). All content is synthetic.
`place` writes one into the store of a private environment, for the project of that environment.
"""

import base64
import hashlib
import json
import os
import pathlib
import sqlite3
import subprocess
import sys
from contextlib import closing

FOLDER = pathlib.Path(__file__).with_name("fixtures") / "h00-sessions"
NAMES = ("v2", "v3", "v4", "v4-pins", "v5", "v6")
KEY = "user.amd_engine.v1"


def files(lab):
    from h00_sessions import APP, TEST

    (lab.project / "app.py").write_text(APP)
    (lab.project / "test_app.py").write_text(TEST)


def record(cli, name):
    from h00_lab import Lab
    from h00_server import server
    from h00_sessions import call, patch

    with Lab() as lab:
        files(lab)
        note = lab.root / "note.md"
        note.write_text("attached text\n")
        replies = [[call("read_range", path="app.py")], patch, [call("run_check")]]
        http = server([*replies, "Fixed.", "Second answer."], [])
        command = [cli, "agent", "chat", "--json", "--non-stream", "--check", "python"]
        command += ["--mode", "isolated-edit", "--workspace", lab.project]
        lines = ["/pin Keep the tests", f"/attach {note}", "Fix add()."]
        lines += [f"/pin Rule {i} " + "x" * 60 for i in range(6)]
        lines += ["Second question.", "/fork other", "/pin Only here", "/switch main"]
        done = subprocess.run(
            [str(c) for c in [*command, "--port", http.server_port]],
            input="\n".join(lines) + "\n",
            env=lab.env,
            capture_output=True,
            text=True,
            check=True,
        )
        http.shutdown()
        told = [json.loads(x) for x in done.stdout.splitlines()]
        assert len(told) == len(lines) and not any("error" in t for t in told), told
        (path,) = lab.sessions.glob("*/default")
        with closing(sqlite3.connect(path / "history.sqlite")) as db:
            data = {
                "version": db.execute("pragma user_version").fetchone()[0],
                "sql": list(db.iterdump()),
            }
        data["objects"] = {
            p.name: base64.b64encode(p.read_bytes()).decode()
            for p in sorted((path / "objects").iterdir())
        }
        text = json.dumps(data, indent=0)
        plain = text + "".join(
            base64.b64decode(v).decode() for v in data["objects"].values()
        )
        assert str(lab.root) not in plain and os.environ["USER"] not in plain
        (FOLDER / f"{name}.json").write_text(text + "\n")


def place(lab, name, session="default"):
    """Writes the fixture as a session of `lab.project` and returns its directory."""
    files(lab)
    data = json.loads((FOLDER / f"{name}.json").read_text())
    project = hashlib.sha256(os.fsencode(lab.project.resolve())).hexdigest()
    path = lab.sessions / project / session
    (path / "objects").mkdir(parents=True, mode=0o700)
    (path / "writer").touch()
    for key, value in data["objects"].items():
        at = path / "objects" / key
        at.write_bytes(base64.b64decode(value))
        at.chmod(0o600)
        s = at.stat()
        # The mark of a file that the agent wrote itself. Without it collection leaves it alone.
        os.setxattr(at, KEY, f"{s.st_dev}:{s.st_ino}:object:{key}".encode())
    with closing(sqlite3.connect(path / "history.sqlite")) as db:
        db.executescript("\n".join(data["sql"]))
        db.execute(f"pragma user_version={data['version']}")
        db.execute("pragma journal_mode=WAL").fetchall()
        db.commit()
    return path


def rows(path, table="events"):
    """Independent look at a database, without changing anything beside it."""
    with closing(sqlite3.connect(f"file:{path}?immutable=1", uri=True)) as db:
        version = db.execute("pragma user_version").fetchone()[0]
        return version, db.execute(f"select * from {table} order by 1").fetchall()


if __name__ == "__main__":
    record(pathlib.Path(sys.argv[1]).resolve(), sys.argv[2])
