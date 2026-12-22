"""Recheck a completed record from the matching checkout without starting a server."""

import argparse
import csv
import hashlib
import json
import re
from collections import Counter
from pathlib import Path

from checks import CHECKS
from clients import VERSIONS, compare, replay, scenarios
from report import counts, read_lines, sdk_plan
from wire import require


def verify_fixtures(out):
    expected = read_lines(out / "fixture-expected.jsonl")
    results = read_lines(out / "fixture-results.jsonl")
    require(
        expected
        == [
            {"id": key, "test": name, "expected": rule}
            for key, (name, rule) in CHECKS.items()
        ],
        "fixture inventory changed",
    )
    log = (out / "fixture.log").read_text()
    passed = Counter(re.findall(r"^test (\S+) \.\.\. ok$", log, re.MULTILINE))
    require(passed == Counter(t["test"] for t in expected), "missing test output")
    for e, r in zip(expected, results, strict=True):
        status = (
            "EXPECTED_REJECT" if e["expected"].startswith(("400 ", "503 ")) else "PASS"
        )
        require(
            r == dict(e, level="fixture", status=status, evidence="fixture.log"),
            e["id"],
            "fixture verdict",
        )


def verify_sdks(out, selected):
    plan = read_lines(out / "sdk-expected.jsonl")
    require(plan == (sdk_plan() if selected else []), "SDK inventory changed")
    with (out / "sdk-coverage.csv").open(newline="") as f:
        csv_rows = list(csv.DictReader(f))
    require(len(csv_rows) == len(plan), "missing SDK records")
    if not selected:
        return
    coverage = iter(csv_rows)
    ids = set()
    for (language, api), version in VERSIONS.items():
        previous = None
        records = read_lines(out / f"{language}-{api}.jsonl")
        for r, data in zip(scenarios(api), records, strict=True):
            require(
                r["id"] == data["id"] and version == data["version"],
                "SDK case or version",
            )
            status, detail = compare(r, data, data["seen"])
            require(data["request_id"] not in ids, "repeated SDK request ID")
            ids.add(data["request_id"])
            if r["name"] == "result":
                replay(api, previous, data)
            previous = data
            require(
                next(coverage)
                == {
                    "language": language,
                    "version": version,
                    "id": r["id"],
                    "status": status,
                    "detail": detail,
                },
                "SDK verdict",
                r["id"],
            )


def audit(out):
    from run import evaluate, inventory

    manifest = json.loads((out / "manifest.json").read_text())
    require(manifest["status"] == "PASS", "run did not pass")
    require(manifest["counts"] == counts(out), "stale counts")
    for name, digest in manifest["files"].items():
        require(
            Path(name).name == name
            and hashlib.sha256((out / name).read_bytes()).hexdigest() == digest,
            "changed artifact",
            name,
        )
    rows = read_lines(out / "expected.jsonl")
    require(rows == inventory(manifest["full"]), "HTTP inventory changed")
    evaluate(rows, read_lines(out / "results.jsonl"))
    verify_fixtures(out)
    verify_sdks(out, manifest["sdk"])
    print("Verified", manifest["counts"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    audit(parser.parse_args().directory)
