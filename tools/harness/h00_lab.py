"""Private environment and independent checks for todo/2026-12-16-h00.md (step 04).

  with Lab() as lab:
      http = server(["Hello."], [])                        # h00_server.py
      done, events = lab.run([CLI, "agent", "run", "--port", str(http.server_port), "Hi"])
      assert not lab.outside(events) and not net(events, "external", "name")

Every program starts with an empty HOME, its own XDG, temporary and session directories and only the variables
in `lab.env`. `lab.run` and `lab.terminal` run it under h00_watch.py: connections that would leave the
machine fail and are listed. Four checks do not depend on each other or on what the product reports:
the observed calls, `manifest` for files, `lab.git_state` for the project and its remote, and `descendants`
for processes that are still there. H00_KEEP=1 keeps the directory.
"""

import contextlib
import ctypes
import hashlib
import json
import os
import pathlib
import shlex
import signal
import stat
import subprocess
import sys
import tempfile
import time
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "cli"))
WATCH = HERE / "h00_watch.py"
DEVICES = ("/dev/", "/proc/")


class Incomplete(AssertionError):
    """The observer did not see everything. The test is OPEN, whatever else it shows."""


def read(log, timeout=10, blind=False):
    """All events of a finished run, including everything its leftover processes did."""
    until = time.monotonic() + timeout
    while True:
        rows = []
        with contextlib.suppress(FileNotFoundError):
            rows = [json.loads(x) for x in log.read_text().split("\n")[:-1]]
        if rows and rows[-1]["kind"] in ("end", "broken"):
            break
        if time.monotonic() > until:
            alive = (
                {r["pid"] for r in rows if r.get("call") in ("start", "exec")}
                if rows
                else set()
            )
            alive -= {r["pid"] for r in rows if r.get("call") == "exit"}
            raise Incomplete(f"no end in {log.name}, still running: {sorted(alive)}")
        time.sleep(0.01)
    if rows[-1]["kind"] == "broken":
        raise Incomplete(rows[-1]["why"])
    if not blind and (found := [r for r in rows if r["kind"] == "blind"]):
        raise Incomplete(f"not observable: {found[:3]}")
    return rows


def changes(events):
    """Attempts to change the file system, failed ones included. `devices` has the rest of /dev."""
    return [
        e
        for e in events
        if e["kind"] == "file"
        and e["access"] == "write"
        and (
            not e["paths"][0].startswith(DEVICES)
            or e["paths"][0].startswith("/dev/shm/")
        )
    ]


def net(events, *scopes):
    return [
        e
        for e in events
        if e["kind"] == "net" and e["call"] != "bind" and e["scope"] in scopes
    ]


def devices(events):
    paths = {p for e in events if e["kind"] == "file" for p in e["paths"]}
    return sorted(
        p for p in paths if p.startswith("/dev/") and not p.startswith("/dev/shm/")
    )


def starts(events):
    return [e for e in events if e.get("call") == "exec" and e["error"] is None]


def manifest(root, limit=64 << 20):
    """What lies below `root`. Files over `limit`, such as weights, are compared without a hash."""
    found = {}
    for folder, folders, files in os.walk(root):
        for name in [*folders, *files]:
            path = pathlib.Path(folder, name)
            s = path.lstat()
            row = {
                "type": stat.filemode(s.st_mode)[0],
                "mode": oct(stat.S_IMODE(s.st_mode)),
            }
            if path.is_symlink():
                row["target"] = os.readlink(path)
            elif stat.S_ISREG(s.st_mode):
                row |= {
                    "size": s.st_size,
                    "blocks": s.st_blocks,
                    "mtime_ns": s.st_mtime_ns,
                }
                if s.st_size <= limit:
                    with path.open("rb") as f:
                        row["sha256"] = hashlib.file_digest(f, "sha256").hexdigest()
            found[str(path.relative_to(root))] = row
    return found


def difference(before, after, ignore=("mtime_ns", "blocks")):
    """{path: "added", "removed" or the changed properties}."""
    out = {p: "added" for p in after if p not in before}
    out |= {p: "removed" for p in before if p not in after}
    for path in before.keys() & after.keys():
        a, b = before[path], after[path]
        keys = [
            k
            for k in sorted(a.keys() | b.keys())
            if a.get(k) != b.get(k) and k not in ignore
        ]
        if keys:
            out[path] = keys
    return out


def descendants(of=None):
    """{pid: command line} of everything below this process, without zombies and observers.

    This process adopts orphans (see Lab), so a detached daemon is found as well."""
    parents, names = {}, {}
    for folder in pathlib.Path("/proc").iterdir():
        if not folder.name.isdigit():
            continue
        with contextlib.suppress(OSError):
            state, parent = (folder / "stat").read_text().rpartition(")")[2].split()[:2]
            parents[int(folder.name)] = int(parent)
            if state not in "ZX":
                line = (folder / "cmdline").read_bytes().split(b"\0")
                names[int(folder.name)] = " ".join(map(os.fsdecode, line)).strip()
    found, todo = {}, [of or os.getpid()]
    while todo:
        parent = todo.pop()
        below = [p for p, q in parents.items() if q == parent]
        todo += below
        found |= {
            p: names[p] for p in below if p in names and str(WATCH) not in names[p]
        }
    return found


class Lab:
    def __init__(self):
        keep = bool(os.environ.get("H00_KEEP"))
        self.folder = tempfile.TemporaryDirectory(prefix="h00-lab-", delete=not keep)
        self.root = pathlib.Path(self.folder.name).resolve()
        self.home, self.project = self.root / "home", self.root / "project"
        self.sessions, self.logs = self.root / "sessions", self.root / "watch"
        self.remote = self.root / "remote.git"
        for path in (
            self.home,
            self.project,
            self.logs,
            self.root / "tmp",
            self.root / "run",
        ):
            path.mkdir(mode=0o700)
        self.env = {
            "PATH": "/usr/bin:/bin",
            "LANG": "C.UTF-8",
            "TERM": "xterm-256color",
            "HOME": str(self.home),
            "TMPDIR": str(self.root / "tmp"),
            "AMD_AGENT_HOME": str(self.sessions),
            "XDG_RUNTIME_DIR": str(self.root / "run"),
            "XDG_CONFIG_HOME": str(self.home / ".config"),
            "XDG_CACHE_HOME": str(self.home / ".cache"),
            "XDG_DATA_HOME": str(self.home / ".local/share"),
            "XDG_STATE_HOME": str(self.home / ".local/state"),
            "GIT_CONFIG_NOSYSTEM": "1",
        }
        # PR_SET_CHILD_SUBREAPER: orphans become children of this process instead of init.
        ctypes.CDLL(None).prctl(36, *[ctypes.c_ulong(x) for x in (1, 0, 0, 0)])

    def __enter__(self):
        return self

    def __exit__(self, *_):
        for log in self.logs.iterdir():
            rows = log.read_text().split("\n")[:-1] if log.suffix == ".log" else []
            if rows and json.loads(rows[-1])["kind"] not in ("end", "broken"):
                # The kernel ends everything an observer follows together with it.
                with contextlib.suppress(ProcessLookupError):
                    os.kill(json.loads(rows[0])["observer"], signal.SIGKILL)
        self.folder.cleanup()

    # Programs under observation

    def observed(self, program, rules=(), block=True, skip=""):
        """A command that stands for `program`. Each start writes the log PID.log."""
        options = ["--rules", json.dumps(rules), "--skip", skip, *["--block"] * block]
        line = shlex.join([sys.executable, "-IB", str(WATCH), *options])
        number = len(list(self.root.glob("observed-*")))
        script = self.root / f"observed-{number}"
        log = shlex.quote(str(self.logs))
        target = shlex.quote(str(program))
        script.write_text(
            f'#!/bin/sh\nexec {line} --log {log}/$$.log -- {target} "$@"\n'
        )
        script.chmod(0o700)
        return script

    def start(self, command, rules=(), block=True, skip="", **options):
        program = self.observed(command[0], rules, block, skip)
        options = {
            "cwd": self.project,
            "env": self.env,
            "stdin": subprocess.DEVNULL,
        } | options
        return subprocess.Popen([program, *command[1:]], **options)

    def log(self, proc):
        return self.logs / f"{proc.pid}.log"

    def run(self, command, input=None, timeout=60, rules=(), **options):
        pipes = dict.fromkeys(("stdin", "stdout", "stderr"), subprocess.PIPE)
        with self.start(command, rules, text=True, **pipes, **options) as proc:
            try:
                out, err = proc.communicate(input, timeout)
            except subprocess.TimeoutExpired:
                proc.kill()
                raise
        done = subprocess.CompletedProcess(command, proc.returncode, out, err)
        return done, read(self.log(proc))

    @contextlib.contextmanager
    def terminal(self, cli, *args, rules=(), **size):
        """The terminal client in a real PTY. Leaving the block ends it and checks the terminal state."""
        import terminal

        with (
            mock.patch.dict(os.environ, self.env, clear=True),
            mock.patch.object(terminal, "BIN", str(self.observed(cli, rules))),
        ):
            term = terminal.Terminal(self.root, *args, **size)
        try:
            yield term
        finally:
            term.close()

    def wait(self, proc, rule, timeout=10):
        """Until a thread is held at the rule's call."""
        until = time.monotonic() + timeout
        while True:
            with contextlib.suppress(FileNotFoundError):
                if f'"kind": "rule", "name": "{rule}"' in self.log(proc).read_text():
                    return
            if proc.poll() is not None or time.monotonic() > until:
                raise AssertionError(f"{rule} was never reached, exit {proc.poll()}")
            time.sleep(0.005)

    def release(self, proc, rule):
        self.log(proc).with_suffix(f".log.{rule}").touch()

    def outside(self, events):
        """Attempts to change something that does not belong to this environment.

        Paths from a sandbox have another root. `manifest` covers what reaches the disk from there."""
        root = str(self.root) + "/"
        return [
            e
            for e in changes(events)
            if "sandbox" not in e
            and not all((p + "/").startswith(root) for p in e.get("real", e["paths"]))
        ]

    # Git

    def git(self, *args, at=None):
        # Without optional locks, a look at the project does not refresh its index.
        env = self.env | {"GIT_OPTIONAL_LOCKS": "0"}
        env |= {
            f"GIT_{w}_DATE": "2026-12-16T12:00:00Z" for w in ("AUTHOR", "COMMITTER")
        }
        return subprocess.run(
            ["/usr/bin/git", *args],
            cwd=at or self.project,
            env=env,
            check=True,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
        ).stdout

    def repository(self):
        """The project as clone of a bare remote, with open work of every kind."""
        (self.home / ".gitconfig").write_text(
            "[user]\n\tname = Lab\n\temail = lab@example.org\n[init]\n\tdefaultBranch = main\n"
        )
        self.git("init", "-q", "--bare", str(self.remote))
        hook = self.remote / "hooks/pre-receive"
        hook.parent.mkdir(exist_ok=True)
        hook.write_text("#!/bin/sh\ncat >>h00-pushes\n")
        hook.chmod(0o700)
        self.git("clone", "-q", str(self.remote), str(self.project))
        for name in ("staged", "edited", "both", "deleted"):
            (self.project / f"{name}.py").write_text(f"name = '{name}'\n")
        (self.project / "endings.txt").write_bytes(b"unix\nwindows\r\nold\rend")
        self.git("add", "-A")
        self.git("commit", "-qm", "First")
        self.git("push", "-q", "origin", "main", "main:develop")
        (self.remote / "h00-pushes").unlink()
        self.git("commit", "-q", "--allow-empty", "-m", "Not pushed")
        (self.project / "both.py").write_text("shelved = 1\n")
        self.git("stash", "-q")
        for name in ("staged", "both"):
            (self.project / f"{name}.py").write_text("staged = 1\n")
        self.git("add", "-A")
        for name in ("edited", "both"):
            (self.project / f"{name}.py").write_text("edited = 2\n")
        (self.project / "deleted.py").unlink()
        (self.project / "new 😀.txt").write_text("untracked\n")

    def git_state(self):
        """Branch, index, stash and configuration of the project, the refs of the remote and all pushes."""
        refs = ("for-each-ref", "--format=%(refname) %(objectname)")
        pushes = self.remote / "h00-pushes"
        return {
            "head": (self.project / ".git/HEAD").read_text(),
            "refs": self.git(*refs),
            "index": self.git("ls-files", "-s"),
            "stash": self.git("stash", "list", "--format=%H"),
            "config": (self.project / ".git/config").read_text(),
            "remote": self.git(*refs, at=self.remote),
            "pushes": pushes.read_text() if pushes.exists() else "",
        }
