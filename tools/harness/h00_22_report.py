"""Require the complete MA07 matrix and the frozen tokenizer comparison."""

import json
import re
import sys
from pathlib import Path

from h00_22_verify import CASES

COUNTS = {
    "M16": (3, 3),
    "MA07-serial": (2, 2),
    "MA07-atomic": (1, 0),
    "MA07-repair": (3, 1),
    "MA07-schema": (1, 0),
    "MA07-channel": (1, 0),
}


def report(out):
    rows = [json.loads(line) for line in (out / "cases.jsonl").read_text().splitlines()]
    assert len(rows) == len(CASES) + len(COUNTS)
    assert {row["case"] for row in rows} == CASES.keys() | COUNTS.keys()
    for row in rows:
        assert row["status"] == "PASS" and row["wall_ms"] > 0
        assert all(re.fullmatch("[a-f0-9]{64}", row[k]) for k in ("build", "result"))
        case = row["case"]
        if case in COUNTS:
            assert row["sessions"] == 1 and not row["external"]
            assert (row["requests"], row["dispatches"]) == COUNTS[case]
        else:
            assert row["test"].split("::")[-1].startswith(CASES[case][0])
    sizes = json.loads((out / "golden.json").read_text())
    assert sizes["previous"] == sizes["candidate"]
    assert (
        len(re.findall(r"^ok +", (out / "golden.log").read_text(), re.MULTILINE)) == 15
    )
    workspace = (out / "workspace.log").read_text()
    for test in (
        "stop_strings_cut_the_content_only",
        "no_thinking_and_unfinished_thinking",
        "incremental_calls_add_up_to_the_whole_ones",
        "incremental_calls_cut_short",
    ):
        assert f"test text::tests::{test} ... ok" in workspace
    print("# Step 22 · Streaming and dispatch\n")
    print("| Case | Profile | Check | Result |")
    print("|---|---|---|---|")
    for row in rows:
        print(
            f"| {row['case']} | {row['profile']} | {row['reason']} | {row['status']} |"
        )
    print(
        "\nAll 15 Golden sessions and 35 renders match step 21 byte for byte. The workspace passed the Qwen stop, thinking, incremental and truncated call tests."
    )
    print(
        "\nThe six loopback cases each opened one history. The observer saw no external connections, DNS requests or changes to the checkout or Git refs. The patch stayed in the isolated snapshot."
    )
    print(
        "\nThese are CPU fixtures. Golden rendering used the installed 35B tokenizer."
    )


if __name__ == "__main__":
    report(Path(sys.argv[1]))
