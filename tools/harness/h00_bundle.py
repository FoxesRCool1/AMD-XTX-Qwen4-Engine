"""Q-T10. Check a locally built tools/pack-xtx.sh archive from the current checkout.

Run in the clean checkout with a private HOME. Only use trusted local builds.
No model or GPU needed. The test executables list their tests without running them.
"""

import argparse
import hashlib
import json
import os
import subprocess
import tarfile
import tempfile
from pathlib import Path

PROGRAMS = {
    "crimson-server",
    "crimson",
    "bench-env",
    "bench-endpoint",
    "device-test",
    "load-test",
}
INPUTS = {
    f"{name}.txt": Path(f"bench/workloads/{name}.txt")
    for name in ("copy", "long", "reason", "novel")
}
INPUTS["check-image-cache.py"] = Path("tools/check-image-cache.py")


def output(*args):
    return subprocess.check_output(args, text=True, timeout=30).strip()


def check(archive, policy):
    commit = output("git", "rev-parse", "HEAD")
    expected = PROGRAMS | INPUTS.keys() | {"SHA256SUMS", "wait-policy.txt"}
    with tempfile.TemporaryDirectory() as tmp, tarfile.open(archive, "r:gz") as tar:
        root = Path(tmp)
        if sorted(tar.getnames()) != sorted(expected) or not all(
            m.isfile() for m in tar
        ):
            raise ValueError("unexpected archive members")
        tar.extractall(root, filter="data")
        hashes = {}
        for name in sorted(expected - {"SHA256SUMS"}):
            data = (root / name).read_bytes()
            for path in (Path.cwd(), Path.home(), os.environ.get("CARGO_HOME")):
                if path and os.fsencode(path) in data:
                    raise ValueError(f"private build path in {name}")
            hashes[name] = hashlib.sha256(data).hexdigest()
            if name in INPUTS and data != INPUTS[name].read_bytes():
                raise ValueError(f"{name} differs from checkout")
            if name in PROGRAMS and (
                not data.startswith(b"\x7fELF")
                or not (root / name).stat().st_mode & 0o100
            ):
                raise ValueError(f"{name} is not an executable ELF")
        manifest = (root / "SHA256SUMS").read_text().splitlines()
        if sorted(manifest) != sorted(
            f"{digest}  {name}" for name, digest in hashes.items()
        ):
            raise ValueError("incomplete or incorrect SHA256SUMS")
        if (root / "wait-policy.txt").read_text() != policy + "\n":
            raise ValueError("wrong wait policy")
        for name in ("crimson", "crimson-server"):
            if f"({commit[:12]})" not in output(root / name, "--version"):
                raise ValueError(f"wrong revision in {name}")
        if output(root / "crimson", "server", "--version") != output(root / "crimson-server", "--version"):
            raise ValueError("crimson server selected the wrong executable")
        for name, test in (
            ("device-test", "device_and_budgets"),
            ("load-test", "upload_and_verify_all"),
        ):
            if f"{test}: test" not in output(root / name, "--list").splitlines():
                raise ValueError(f"missing {test} in {name}")
        return {
            "commit": commit,
            "policy": policy,
            "members": len(expected),
            "private_paths": 0,
            "sha256": hashes,
        }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("policy", choices=("poll", "blocking"))
    args = parser.parse_args()
    print(json.dumps(check(args.archive, args.policy)))
