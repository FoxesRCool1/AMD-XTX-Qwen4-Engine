"""Replay observed file writes in isolated session images. No block device access."""

import hashlib
import json
import os
import sqlite3
import subprocess
import sys
import time
from collections import Counter
from contextlib import closing
from pathlib import Path
from tempfile import TemporaryDirectory

from h00_19_verify import result, sha
from h00_lab import Lab, net, read
from h00_store_cleanup import grow
from h00_store_fixtures import KEY, place
from h00_work_apply import NEW, OLD, setup

DB = "history.sqlite"
WAL = DB + "-wal"
SYNC = {"fsync", "fdatasync"}


def image(folder, project, blobs):
    files = {}
    for root in (folder, project):
        for path in root.rglob("*"):
            # The WAL index is volatile and rebuilt during recovery.
            if not path.is_file() or path.name.endswith("-shm"):
                continue
            key = sha(path)
            if not (blobs / key).exists():
                (blobs / key).write_bytes(path.read_bytes())
            name = str(path.relative_to(root))
            files[("project/" if root == project else "") + name] = key
    return files


def record(folder, project, blobs):
    """Sample while the single writer is stopped on successful syscall return."""
    import h00_watch as watch

    class Recorder(watch.Tracer):
        def rule(self, event, when):
            if (
                when == "exit"
                and event.get("access") == "write"
                and event.get("error") is None
            ):
                paths = [Path(p) for p in event["paths"]]
                if any(
                    p.is_relative_to(root) for p in paths for root in [folder, project]
                ):
                    self.write(
                        kind="image",
                        op=event["call"],
                        path=paths[0].name,
                        files=image(folder, project, blobs),
                    )
            return super().rule(event, when)

    watch.Tracer = Recorder
    watch.main()


def trace(lab, folder, cli, args, blobs):
    start = image(folder, lab.project, blobs)
    log = lab.logs / "writes.log"
    rules = [
        {
            "calls": [
                "write",
                "pwrite64",
                "writev",
                "pwritev",
                "pwritev2",
                "copy_file_range",
                "fallocate",
                *sorted(SYNC),
            ],
            "when": "exit",
            "nth": 1000000,
        }
    ]
    cmd = [
        sys.executable,
        "-B",
        Path(__file__).resolve(),
        "--record",
        folder,
        lab.project,
        blobs,
        "--log",
        log,
        "--block",
        "--rules",
        json.dumps(rules),
        "--",
        cli,
        "agent",
        *args,
    ]
    p = subprocess.run(
        cmd, env=lab.env, cwd=lab.project, capture_output=True, timeout=30, check=False
    )
    assert p.returncode == 0, p.stderr[-350:]
    events = read(log)
    assert not net(events, "external", "name", "loopback")
    writes = [r for r in events if r["kind"] == "image"]
    assert writes and writes[-1]["files"] == image(folder, lab.project, blobs)
    assert any(r["op"] in SYNC for r in writes)
    return start, writes


def cuts(initial, writes, blobs):
    """Ordered namespace snapshots plus lost and reordered dirty data sectors."""
    stable = initial.copy()
    yield "start", initial
    for pos, row in enumerate(writes, 1):
        files, op, name = row["files"], row["op"], row["path"]
        if op in SYNC:
            if name in files:
                stable[name] = files[name]
            elif name == "default":
                # Publish already synced copy names at the directory barrier.
                for k, v in files.items():
                    if k.startswith("history-v"):
                        stable[k] = v
            elif name in ("objects", "project"):
                prefix = name + "/"
                stable = {k: v for k, v in stable.items() if not k.startswith(prefix)}
                stable.update({k: v for k, v in files.items() if k.startswith(prefix)})
        for key in [DB, WAL]:
            if key not in files and key == WAL:
                stable.pop(key, None)
        label = f"{pos}-{op}"
        yield label + "-prefix", files
        yield (
            label + "-flushed",
            {
                k: v
                for k, v in stable.items()
                if k in initial or k.startswith("history")
            },
        )
        for key in (DB, WAL):
            if key not in files or stable.get(key) == files[key]:
                continue
            old = (blobs / stable[key]).read_bytes() if key in stable else b""
            new = (blobs / files[key]).read_bytes()
            # Preserve file length as seen at the cut. Replay alternating
            # 512-byte sectors from disk and cache, including commit headers.
            for parity in [0, 1]:
                dirty = bytearray(new)
                for offset in range(parity * 512, len(new), 1024):
                    width = min(len(new) - offset, 512)
                    dirty[offset : offset + width] = old[offset : offset + width].ljust(
                        width, b"\0"
                    )
                digest = hashlib.sha256(dirty).hexdigest()
                if not (blobs / digest).exists():
                    (blobs / digest).write_bytes(dirty)
                yield f"{label}-{key}-{parity}", files | {key: digest}


def state(path):
    with closing(sqlite3.connect(path)) as db:
        assert db.execute("pragma integrity_check").fetchall() == [("ok",)]
        version = db.execute("pragma user_version").fetchone()[0]
        events = db.execute("select * from events order by seq").fetchall()
        if version == 7:
            assert db.execute("select seq from journal order by seq").fetchall() == [
                (r[0],) for r in events
            ]
        retired = (
            db.execute("select * from retired order by seq").fetchall()
            if version >= 6
            else []
        )
        return (version, events, retired)


def verify(lab, cli, folder, blobs, data, before, after, case):
    with TemporaryDirectory(dir=lab.root) as tmp:
        target = Path(tmp) / folder.relative_to(lab.sessions)
        (target / "objects").mkdir(parents=True)
        for key, digest in data.items():
            f = target / key
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_bytes((blobs / digest).read_bytes())
            f.chmod(0o600)
            if key.startswith("objects/"):
                st = f.stat()
                os.setxattr(f, KEY, f"{st.st_dev}:{st.st_ino}:object:{f.name}".encode())
        if case == "apply":
            assert (target / "project/app.py").read_text() in [OLD, NEW]
        current = state(target / DB)
        # A schema upgrade and the first pin can be separate commits.
        pending = case == "apply" and current == (after[0], after[1][:-1], after[2])
        assert (
            current in [before, after]
            or pending
            or (case == "v5" and current == (6, before[1], before[2]))
        ), (current[0], len(current[1]))
        if case == "apply":
            project_file = (target / "project/app.py").read_text()
            if pending:
                assert "apply_start" in current[1][-1]
                assert current[1][:-1] == before[1]
            else:
                assert project_file == (OLD if current == before else NEW)
        if case in ["v5", "v6"]:
            copy = target / f"history-{case}.sqlite"
            if copy.exists() or current[0] != before[0]:
                assert copy.exists() and state(copy) == before
        p = subprocess.run(
            [cli, "agent", "recall", "--json"],
            env=lab.env | {"AMD_AGENT_HOME": tmp},
            cwd=lab.project,
            timeout=5,
            capture_output=True,
            check=False,
        )
        assert p.returncode == 0, p.stderr[-300:]
        if case == "save":
            assert json.loads(p.stdout)["data"]["pins"] == (
                ["first"] if current == before else ["first", "second"]
            )
        if case == "gc":
            check = subprocess.run(
                [cli, "agent", "gc", "--keep", "1"],
                env=lab.env | {"AMD_AGENT_HOME": tmp},
                cwd=lab.project,
                timeout=5,
                capture_output=True,
                check=False,
            )
            assert check.returncode == 0, check.stderr[-300:]
        if pending:
            # The workspace path participates in the session key. Restore the
            # recorded bytes at that path in this private lab before retrying.
            app = lab.project / "app.py"
            app.write_text(project_file)
            check = subprocess.run(
                [cli, "agent", "apply", "app.py"],
                env=lab.env | {"AMD_AGENT_HOME": tmp},
                cwd=lab.project,
                timeout=5,
                capture_output=True,
                check=False,
            )
            assert check.returncode and b"pending" in check.stderr, check.stderr
            assert app.read_text() == project_file and state(target / DB) == current
            return "pending-old" if project_file == OLD else "pending-new"
        return "old" if current == before else "new" if current == after else "upgraded"


def exercise(lab, cli, case):
    start = time.monotonic()
    if case in ["v5", "v6"]:
        folder = place(lab, case)
        args = ["pin", "new"] if case == "v5" else ["migrate", "--apply"]
    elif case == "gc":
        folder = grow(lab, cli, count=3)
        args = ["gc", "--keep", "1", "--apply"]
    else:
        if case == "apply":
            setup(lab, cli)
            args = ["apply", "app.py"]
        else:
            assert lab.run([cli, "agent", "pin", "first"])[0].returncode == 0
            args = ["pin", "second"]
        (folder,) = lab.sessions.glob("*/default")
    before = state(folder / DB)
    blobs = lab.root / "recorded"
    blobs.mkdir()
    initial, writes = trace(lab, folder, cli, args, blobs)
    after = state(folder / DB)
    assert before != after
    if case == "apply":
        assert (lab.project / "app.py").read_text() == NEW
        assert any(row["op"] == "renameat2" for row in writes)
    seen = set()
    counts = Counter()
    total = 0
    for at, data in cuts(initial, writes, blobs):
        total += 1
        key = tuple(sorted(data.items()))
        if key in seen:
            continue
        seen.add(key)
        try:
            counts[verify(lab, cli, folder, blobs, data, before, after, case)] += 1
        except Exception as error:
            raise AssertionError((case, at, str(error))) from error
    assert counts["old"] and counts["new"] and len(seen) > 2
    if case == "apply":
        assert counts["pending-old"] and counts["pending-new"]
    result(
        start,
        "power-" + case,
        "file write replay",
        sha(cli),
        "prefix, flushed and alternating dirty sector images",
        json.dumps(sorted(seen)).encode(),
        test="exercise",
        cuts=total,
        distinct=len(seen),
        states=counts,
        operations=Counter(row["op"] for row in writes),
    )


if __name__ == "__main__":
    if sys.argv[1] == "--record":
        inputs = list(map(Path, sys.argv[2:5]))
        del sys.argv[1:5]
        record(*inputs)
    else:
        for name in sys.argv[3:] or ["save", "apply", "v5", "v6", "gc"]:
            with Lab() as private:
                exercise(
                    private, Path(sys.argv[2 if name == "v5" else 1]).resolve(), name
                )
