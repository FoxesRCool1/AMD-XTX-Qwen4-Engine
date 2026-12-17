"""Empty project defaults and explicit permission boundaries through a real TUI."""
import json
from pathlib import Path
import tempfile
import unittest

from regressions import response
from terminal import Terminal


class NewProject(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.project = self.root / "project"
        self.project.mkdir()
        self.path = self.project / "index.html"

    def start(self, *args, replies=None):
        script = self.root / "script"
        script.write_text(json.dumps(replies or [
            response("write_file", path="index.html", content="one"), response(),
            response("read_range", path="index.html"),
            response("write_file", path="index.html", content="two"), response(),
        ]))
        term = Terminal(self.root, "--replay", script, *args, w=120, h=32)
        self.addCleanup(term.close)
        term.until("REPLAY")
        return term

    def test_create_and_update(self):
        term = self.start()
        term.send("Create index.html\r")
        term.until("Saved index.html")
        self.assertEqual(self.path.read_text(), "one")
        term.send("Update it\r")
        term.until("read_range")
        term.until("Saved index.html")
        term.until("Turn finished")
        self.assertEqual(self.path.read_text(), "two")

    def test_user_change_wins(self):
        term = self.start()
        term.send("create\r")
        term.until("Saved index.html")
        self.path.write_text("external")
        term.send("update\r")
        term.until("Save failed")
        self.assertEqual(self.path.read_text(), "external")

    def test_new_path_conflict(self):
        term = self.start()
        self.path.write_text("editor")
        term.send("create\r")
        term.until("path already exists")
        self.assertEqual(self.path.read_text(), "editor")

    def test_isolated_stays_isolated(self):
        term = self.start("--mode", "isolated-edit", "--edit-handles")
        term.send("create\r")
        term.until("Turn finished")
        term.send("/diff\r")
        term.until("+++ b/index.html")
        self.assertFalse(self.path.exists())

    def readonly(self, *args):
        term = self.start(*args)
        term.send("/permissions\r")
        term.until('"isolated_edit": false')
        term.send(b"\x1b")
        term.until("Crimson")
        self.assertFalse(self.path.exists())

    def test_read_only(self):
        self.readonly("--mode", "read-only")

    def test_no_tools(self):
        self.readonly("--no-tools")

    def test_hidden_file_is_not_empty(self):
        (self.project / ".hidden").touch()
        self.readonly()

    def test_history_switch_ends_automatic_writes(self):
        term = self.start()
        term.send("/new other\r")
        term.until("other / main")
        term.send("/permissions\r")
        term.until('"isolated_edit": false')
        term.send(b"\x1b")
        term.until("Crimson")
        self.assertFalse(self.path.exists())

    def test_directory_replacement_cannot_redirect_save(self):
        term = self.start()
        old = self.root / "moved"
        self.project.rename(old)
        self.project.mkdir()
        term.send("create\r")
        term.until("project directory changed")
        self.assertFalse(self.path.exists())
        self.assertFalse((old / "index.html").exists())

    def test_incomplete_turn(self):
        term = self.start(replies=[response("write_file", path="index.html", content="one")])
        term.send("create\r")
        term.until("replay exhausted")
        self.assertFalse(self.path.exists())


if __name__ == "__main__":
    unittest.main()
