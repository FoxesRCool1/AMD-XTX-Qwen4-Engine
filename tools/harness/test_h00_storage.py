"""Model-free checkpoint B tests for reading, migration and collection."""

import json
import os
import sqlite3
import subprocess
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from types import SimpleNamespace

from h00_store_fixtures import NAMES, place, rows
from session_state import database, verified_pack_bytes

CLI = Path(os.getenv("HARNESS_CLI", "target/release/crimson")).resolve()


class Storage(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        home = Path(tmp.name)
        self.lab = SimpleNamespace(project=home / "project", sessions=home / "sessions")
        self.lab.project.mkdir()
        self.env = {
            "PATH": os.defpath,
            "HOME": tmp.name,
            "AMD_AGENT_HOME": str(self.lab.sessions),
        }

    def call(self, *args, session="default", success=True):
        p = subprocess.run(
            [
                CLI,
                "agent",
                args[0],
                "--workspace",
                self.lab.project,
                "--session",
                session,
                "--json",
                *args[1:],
            ],
            check=False,
            env=self.env,
            cwd=self.lab.project,
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(p.returncode == 0, success, p.stderr)
        return json.loads(p.stdout)["data"] if success else p.stderr

    def test_read_then_migrate_once(self):
        for name in NAMES:
            with self.subTest(version=name):
                path = place(self.lab, name, session=name)
                db = path / "history.sqlite"
                version, events = rows(db)
                original = self.call("recall", session=name)
                self.assertEqual(rows(db), (version, events))
                self.assertFalse(list(path.glob("history-v*")))
                self.call("pin", "First", session=name)
                self.call("pin", "Second", session=name)
                backup = path / f"history-v{version}.sqlite"
                self.assertEqual(list(path.glob("history-v*")), [backup])
                self.assertEqual(rows(backup), (version, events))
                current, after = rows(db)
                self.assertEqual(current, 7)
                self.assertEqual(after[: len(events)], events)
                self.assertEqual(len(after), len(events) + 2)
                with database(db) as conn:
                    self.assertGreater(verified_pack_bytes(conn, set()), 0)
                self.call("gc", "--keep", "1", "--apply", session=name)
                self.assertEqual(
                    self.call("recall", session=name)["pins"],
                    [*original["pins"], "First", "Second"],
                )
                db.replace(path / "new.sqlite")
                db.write_bytes(backup.read_bytes())
                self.assertEqual(self.call("recall", session=name), original)

    def test_damaged_retained_state_blocks_collection(self):
        path = place(self.lab, "v5")
        db = path / "history.sqlite"
        self.call("pin", "earlier")
        self.call("pin", "latest")
        with closing(sqlite3.connect(db)) as conn:
            changed = conn.execute(
                "update state_objects set body=x'00' where key="
                "(select state from events order by seq desc limit 1)"
            )
            self.assertEqual(changed.rowcount, 1)
            conn.commit()
        before = rows(db, "state_objects")
        error = self.call("gc", "--keep", "1", "--apply", success=False)
        self.assertIn("cannot read revision", error)
        self.assertEqual(rows(db, "state_objects"), before)
        self.assertEqual(rows(db, "retired")[1], [])


if __name__ == "__main__":
    unittest.main()
