"""Operator side of SWE-bench Live. The agent sees a statement and a restricted tool capability."""

import json
import os
import subprocess
import sys

import agent
from adapters import rust_agent

REV = "f04ca5c17493fea076b3ae0eee7d21916c074bda"


def rollout(statement, tool, arm, seed, limits):
    if not isinstance(statement, str) or not statement.strip():
        raise TypeError("statement only")
    driver = rust_agent if os.environ.get("AMD_AGENT_BINARY") else agent
    return driver.solve(statement, arm, seed, limits, "http://127.0.0.1:18971", tool)


def check_selection(local_dataset, predictions):
    if (
        local_dataset.suffix != ".jsonl"
        or local_dataset.is_symlink()
        or not local_dataset.is_file()
        or not predictions
        or any(not isinstance(diff, str) for diff in predictions.values())
    ):
        raise ValueError("operator-selected local instances required")
    # The upstream evaluator silently filters unmatched IDs.
    with local_dataset.open() as stream:
        keys = [json.loads(line)["instance_id"] for line in stream]
    if (
        len(keys) != len(predictions)
        or set(keys) != set(predictions)
        or any(
            not isinstance(k, str)
            or not k.strip()
            or k in (".", "..")
            or "/" in k
            or "\\" in k
            or "\0" in k
            for k in keys
        )
    ):
        raise ValueError("invalid or unmatched selection")


def read_results(results, predictions):
    """Trusted grader VM only. Process success can include evaluator exceptions."""

    def read(path):
        if path.is_symlink() or path.parent.is_symlink() or not path.is_file():
            raise ValueError("missing official result")
        return json.loads(path.read_bytes())

    summary = read(results / "results.json")
    groups = {}
    for kind in ("submitted", "success", "failure", "empty_patch", "error", "incomplete"):
        ids = summary[kind + "_ids"]
        if not isinstance(ids, list) or len(ids) != len(set(ids)) or summary[kind] != len(ids):
            raise ValueError("invalid official counts")
        groups[kind] = set(ids)
    empty = {k for k, diff in predictions.items() if not diff.strip()}
    passed, failed = groups["success"], groups["failure"]
    if (
        groups["error"]
        or groups["incomplete"]
        or groups["submitted"] != set(predictions)
        or groups["empty_patch"] != empty
        or passed & failed
        or passed | failed != set(predictions) - empty
    ):
        raise ValueError("incomplete or inconsistent grading")
    for key in passed | failed:
        report = read(results / key / "report.json")
        if report["instance_id"] != key or report["resolved"] is not (key in passed):
            raise ValueError("official report mismatch")
    return {key: int(key in passed) for key in predictions}


def grade(checkout, local_dataset, output, predictions):
    rev = subprocess.check_output(["git", "-C", checkout, "rev-parse", "HEAD"], text=True).strip()
    if rev != REV or subprocess.check_output(["git", "-C", checkout, "status", "--porcelain"]):
        raise ValueError("grader revision")
    check_selection(local_dataset, predictions)
    output.mkdir()
    patch = output / "predictions.json"
    patch.write_text(json.dumps({key: {"model_patch": diff} for key, diff in predictions.items()}))
    subprocess.run(
        [
            sys.executable,
            "-m",
            "evaluation.evaluation",
            "--dataset",
            local_dataset.resolve(),
            "--platform",
            "linux",
            "--patch_dir",
            patch.resolve(),
            "--output_dir",
            output.resolve() / "results",
            "--workers",
            "1",
            "--overwrite",
            "0",
        ],
        cwd=checkout,
        check=True,
    )
    return read_results(output / "results", predictions)
