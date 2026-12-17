"""Reduce trusted local CI output to measurements, build identities and test names."""

import argparse
import hashlib
import json
import re
import subprocess
from pathlib import Path

from h00_18_verify import sha
from h00_golden import clean, first_difference, intended
from h00_suite import rust_tests

FOCUS = (
    "agent/src/backend",
    "agent/src/runtime",
    "agent/src/handoff",
    "agent/src/session",
    "agent/src/wire",
    "server/src/engine_worker/snapshot",
    "gguf/src/locate",
    "benchrun/src/lib",
)


def quality(path):
    data = json.loads(path.read_text())
    longest = {}
    for prefix in FOCUS:
        functions = [
            r for r in data["functions"] if r["file"].startswith("crates/" + prefix)
        ]
        longest[prefix] = sorted(functions, key=lambda x: -x["lines"])[:3]
    return {
        "commit": data["commit"],
        "features": data["features"],
        "files": len(data["files"]),
        "code": sum(r["code"] for r in data["files"]),
        "max_complexity": max(r["complexity"] for r in data["functions"]),
        "longest": longest,
        "crates": data["crates"],
        "modules": data["modules"],
    }


def golden(out):
    old = json.loads(Path("bench/results/H00-20261216/golden-a.json").read_text())
    new = json.loads((out / "golden.json").read_text())
    changed = {}
    hashes = {}
    assert new["sessions"].keys() == old["sessions"].keys()
    for name, session in new["sessions"].items():
        expected = clean(old["sessions"][name], [])
        assert not first_difference(expected, intended(name, session, changed))
        hashes[name] = session["rendered"]
    return {"changes": changed, "rendered": hashes, "version": new["version"]}


def git(src, *args):
    return subprocess.check_output(["git", "-C", src, *args], text=True).strip()


def collect(out, dest):
    src = out / "src"
    commit = git(src, "rev-parse", "HEAD")
    for root in [src, out / "inputs", out / "b", out / "comparison"]:
        assert not git(root, "status", "--porcelain")
    assert git(out / "inputs", "rev-parse", "HEAD") == commit
    assert git(out / "b", "rev-parse", "HEAD") == git(src, "rev-parse", "h00-b-rc2^{}")
    assert git(src, "rev-parse", "HEAD^") == git(src, "rev-parse", "h00-c^{}")
    report = {
        "commit": commit,
        "tree": git(src, "rev-parse", "HEAD^{tree}"),
        "directories": {
            p: git(src, "rev-parse", "HEAD:" + p)
            for p in (".github", "crates", "tools")
        },
        "workflow": sha(src / ".github/workflows/ci.yml"),
        "cli": sha(out / "cli"),
        "fallback": sha(out / "b/target/release/amd-engine"),
        "rust": subprocess.check_output(["rustc", "--version"], text=True).strip(),
        "shader": (out / "ci-2.log").read_text().strip(),
        "golden": golden(out),
        "baseline": quality(out / "quality-b.json"),
        "candidate": quality(src / "target/h00-quality.json"),
    }
    records = []
    for line in (out / "ci.jsonl").read_text().splitlines():
        row = json.loads(line)
        path = out / (row["case"] + ".log")
        assert sha(path) == row["result"]
        log = path.read_text(errors="replace")
        if "cargo test" in row["command"]:
            row["selected"] = [
                t["test"]
                for t in rust_tests(log)
                if t["result"] == "ok"
                and re.search(
                    "m30_|ma11_checkpoint5|m05_unknown|ma12_profile|checkout_fallback",
                    t["test"],
                )
            ]
        if match := re.search(r"^Ran (\d+) tests?", log, re.MULTILINE):
            row["ran"] = int(match[1])
            row["skips"] = sum(map(int, re.findall(r"skipped=(\d+)", log)))
        records.append(json.dumps(row))
    report["commands_sha256"] = hashlib.sha256(
        "\n".join(json.loads(r)["command"] for r in records).encode()
    ).hexdigest()
    dest.mkdir(parents=True, exist_ok=True)
    (dest / "ci.jsonl").write_text("\n".join(records) + "\n")
    (dest / "builds.json").write_text(json.dumps(report, indent=2) + "\n")
    for name in (
        "cases.jsonl",
        "adapters.jsonl",
        "bundles.jsonl",
        "host/summary.jsonl",
    ):
        (dest / Path(name).name).write_bytes((out / name).read_bytes())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("dest", type=Path)
    args = parser.parse_args()
    collect(args.out, args.dest)
