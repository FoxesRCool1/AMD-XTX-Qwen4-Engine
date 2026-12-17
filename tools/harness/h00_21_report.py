"""Recheck the step 21 measurements. Missing or divergent results fail."""

import json
import sys
from pathlib import Path

from h00_19_verify import sha

EXPECTED = {
    "MA06-import",
    "M43",
    "MA06-rollback",
    "MA06-open",
    "MA06-plan",
    "MA06-cache",
    "MA06-reopen",
    "M42",
}


def golden(previous, candidate):
    sizes = []
    histories = []
    for path in (previous, candidate):
        doc = json.loads(path.read_text())
        sessions = doc["sessions"]
        assert len(sessions) == 15
        assert sum(len(s["rendered"]) for s in sessions.values()) == 35
        (clear,) = (
            r["data"]
            for r in sessions["side-and-clear"]["events"]
            if "stored_bytes" in str(r)
        )
        sizes.append(clear.pop("stored_bytes"))
        histories.append(doc)
    assert histories[0] == histories[1]
    return {
        "before": sizes[0],
        "after": sizes[1],
        "previous": sha(previous),
        "candidate": sha(candidate),
    }


def report(folder):
    cases = [
        json.loads(line) for line in (folder / "cases.jsonl").read_text().splitlines()
    ]
    assert len(cases) == len(EXPECTED) and {r["case"] for r in cases} == EXPECTED
    assert {r["status"] for r in cases} == {"PASS"}
    assert len({r["build"] for r in cases}) == 1
    faults = [
        json.loads(line) for line in (folder / "faults.jsonl").read_text().splitlines()
    ]
    assert len(faults) == 6 and all(r["result"] == "PASS" for r in faults)
    (m42,) = (r for r in cases if r["case"] == "M42")
    assert sha(folder / "faults.jsonl") == m42["result"]
    counts = [sum(r["steps"].values()) for r in faults if "steps" in r]
    assert counts == m42["counts"] and len(counts) == 3 and min(counts) > 40
    print("# Step 21 · Local verification\n")
    print("| Case | Profile | Check | Result |")
    print("|---|---|---|---|")
    for row in cases:
        print(
            f"| {row['case']} | {row['profile']} | {row['reason']} | {row['status']} |"
        )
    print(f"\n{counts[0]} kills, {counts[1]} ENOSPC and {counts[2]} EIO injections.")
    sizes = json.loads((folder / "golden.json").read_text())
    print(
        f"\nAll 15 Golden sessions and 35 renders match step 20 except for the reported allocation after clear. It changed from {sizes['before']:,} to {sizes['after']:,} bytes."
    )


if __name__ == "__main__":
    if len(sys.argv) == 3:
        print(json.dumps(golden(*map(Path, sys.argv[1:]))))
    else:
        report(Path(sys.argv[1]))
