"""Step 30. Exercise the documented rollback on disposable data and audit local bundles."""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tarfile
import time
from pathlib import Path

from h00_19_verify import result, sha
from h00_29_measure import BUILDS
from h00_bundle import PROGRAMS
from h00_lab import Lab, manifest
from h00_store_fixtures import place, rows
from h00_store_upgrade import PINS


def rollback(cli, old, role):
    start = time.monotonic()
    with Lab() as lab:
        session = place(lab, "v6")
        db = session / "history.sqlite"
        before = rows(db)

        def run(binary, *args, refused=False):
            p = subprocess.run(
                [binary, "agent", *args, "--json"],
                cwd=lab.project,
                env=lab.env,
                text=True,
                capture_output=True,
                timeout=20,
                check=False,
            )
            if refused:
                assert p.returncode > 0 and "newer" in p.stderr, p.stderr
                return
            assert p.returncode == 0, p.stderr
            return json.loads(p.stdout)["data"]

        def read(binary):
            return {k: run(binary, k) for k in ("recall", "diff", "tree")}

        original = read(old)
        recall = original["recall"]
        assert recall["pins"] == PINS and recall["tests"] and recall["attachments"]
        assert original["diff"]["diff"] and before[0] == 6
        snapshot = manifest(session)
        assert run(cli, "migrate", "--dry-run")["from"] == 6
        assert manifest(session) == snapshot
        assert run(cli, "migrate", "--apply")["changed"]
        assert rows(db) == (7, before[1])
        backup = session / "history-v6.sqlite"
        assert rows(backup) == before
        run(cli, "pin", "Format seven only")
        newer = read(cli)
        assert newer["recall"]["pins"] == [*PINS, "Format seven only"]
        run(old, "pin", "Must fail", refused=True)
        assert read(cli) == newer
        # The closed original, including any SQLite side files, stays together.
        saved = lab.root / "saved"
        session.rename(saved)
        shutil.copytree(saved, session)
        for part in ("", "-wal", "-shm", "-journal"):
            db.with_name(db.name + part).unlink(missing_ok=True)
        shutil.copy2(backup, db)
        assert rows(db) == before and read(old) == original
        run(old, "pin", "Back on B")
        assert run(old, "recall")["pins"] == [*PINS, "Back on B"]
        assert rows(backup) == before
        session.rename(lab.root / "separate-b")
        saved.rename(session)
        assert read(cli) == newer
        result(
            start,
            "rollback-" + role,
            "local SQLite",
            sha(cli),
            "old write refused on v7, restored v6 read/write, v7 reopened separately",
            json.dumps([original, newer], sort_keys=True).encode(),
            seed=None,
            old_build=sha(old),
            versions=[6, 7, 6, 7],
            pins=len(PINS),
            events=len(before[1]),
            tests=len(recall["tests"]),
            attachments=len(recall["attachments"]),
        )


def audit(root, revision, baseline):
    seen = set()
    for path in sorted((root / "target/xtx-bundle").glob("*.tar.gz")):
        start = time.monotonic()
        with tarfile.open(path, "r:gz") as archive:
            policy = archive.extractfile("wait-policy.txt").read().decode().strip()
            assert policy not in seen
            seen.add(policy)
            paths = [os.fsencode(p) for p in (root, Path.home())]
            matches = []
            digests = {}
            for name in sorted(PROGRAMS):
                data = archive.extractfile(name).read()
                if any(p in data for p in paths):
                    matches.append(name)
                digests[name] = hashlib.sha256(data).hexdigest()
        assert bool(matches) == baseline, (policy, matches)
        result(
            start,
            "F25-" + ("control" if baseline else "candidate"),
            policy,
            revision,
            "known leak reproduced" if baseline else "builder paths absent",
            json.dumps(digests).encode(),
            seed=None,
            matches=matches,
            programs=digests,
            archive=sha(path),
        )
    assert seen == {"poll", "blocking"}


def revision(root):
    def git(*args):
        return subprocess.check_output(["git", "-C", root, *args], text=True).strip()

    assert not git("status", "--porcelain")
    return git("rev-parse", "HEAD")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("control", type=Path)
    parser.add_argument("fallback", type=Path)
    parser.add_argument("comparison", type=Path)
    args = parser.parse_args()
    for root, baseline in [(args.control, True), (args.candidate, False)]:
        audit(root.resolve(), revision(root), baseline)
    cli = args.candidate.resolve().parent / "cli"
    for binary, rev in [
        (cli, revision(args.candidate)),
        (args.fallback, "ec6da88ec6cb"),
    ]:
        version = subprocess.check_output([binary, "--version"], text=True)
        assert f"({rev[:12]})" in version, version
    assert sha(args.comparison) == BUILDS["B"]
    for binary, role in [(args.fallback, "rc2"), (args.comparison, "comparison")]:
        rollback(cli, binary.resolve(), role)
