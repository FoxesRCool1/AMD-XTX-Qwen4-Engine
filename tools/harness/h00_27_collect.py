"""Extract observations without publishing transcripts, environment or local paths."""

import hashlib
import json
import re
from pathlib import Path

SRC = Path("target/step27")
OUT = Path("bench/results/H00-20261216/step27")
C = "3c68b81a55af782e867a372268b7ddc98b531942"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read(name):
    return (SRC / name).read_text()


def rows(name):
    return [
        json.loads(line) for line in read(name).splitlines() if line.startswith("{")
    ]


def save(name, data):
    (OUT / name).write_text(
        "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in data)
    )


def process():
    names = "control effects t03 t07 work run status queue live_safety faults store idle card run-card"
    for name in names.split():
        file = name + ".jsonl"
        if not (SRC / file).exists():
            continue
        for row in rows(file):
            check = row["check"]
            # Keep all failed attempts in the audit trail. The reruns replace
            # whole test groups, including the originally passing subcases.
            replaced = (
                name == "effects"
                and check.startswith(("T03 ", "T07 "))
                and (SRC / "t03.jsonl").exists()
                and (SRC / "t07.jsonl").exists()
            )
            yield {
                "group": name,
                "check": check,
                "result": row["result"],
                "replaced": replaced,
                "seconds": row.get("seconds"),
                "steps": row.get("steps"),
                "sha256": digest(json.dumps(row, sort_keys=True).encode()),
            }


def collect():
    OUT.mkdir(exist_ok=True, parents=True)
    commands = rows("host/summary.jsonl")
    assert all(r["commit"] == C for r in commands)
    save("commands.jsonl", commands)
    save("process.jsonl", process())
    save(
        "resources.jsonl",
        rows("idle.jsonl")
        + [r for r in rows("run.jsonl") if r["check"].startswith("T22 ")],
    )
    save(
        "groups.jsonl",
        (
            {"group": label, "exit": int(code), "seconds": int(seconds)}
            for name in ("host", "model")
            for line in read(name + "-cases.txt").splitlines()
            for label, code, seconds in [line.split()]
        ),
    )
    save("bundles.jsonl", rows("bundles.jsonl"))
    save("power.jsonl", rows("power.jsonl"))
    save("state.jsonl", rows("ma12.log"))
    models = []
    for group in [
        "budgets",
        "storage",
        "parser",
        "actions",
        "switch",
        "diagnostics",
        "crash",
        "cycles",
        "approval",
        "slots",
    ]:
        models.extend(rows(group + ".log"))
    save("models.jsonl", models)
    for name in ("h20-git-demo", "h20-order", "h20-compaction"):
        save(name + ".jsonl", rows("host/logs/" + name + ".log"))
    rust = rows("host/tests.jsonl")
    for test in rust:
        test.pop("note", None)
    save("rust.jsonl", rust)
    records = []
    for group in [
        "snapshot-c",
        "snapshot-fixed",
        "harness-fixed",
        "mutation",
        "clippy",
        "shadow",
        "routing",
        "ma08",
        "ma09",
        "golden",
        "ma12",
    ]:
        log = read(group + ".log")
        matches = [
            line
            for line in log.splitlines()
            if re.match(
                r"^(?:test .* \.\.\. (?:ok|FAILED)$|test_\w+ \(.*\) \.\.\. ok$|Ran \d+ tests|FAIL: |OK\b|test result: |ok   |serial Side|corrupt checkpoint|  (?:left|right): Array| right: Array|    Finished )",
                line,
            )
        ]
        records.append(
            {"group": group, "sha256": digest(log.encode()), "evidence": matches}
        )
    for line in read("host/logs/harness-all.log").splitlines():
        if line.startswith("FAIL:"):
            records.append({"group": "harness-c", "evidence": [line]})
    save("checks.jsonl", records)
    gpu = []
    for sub in (
        "rollback",
        "native",
        "effects",
        "run",
        "bounds",
        "fence",
        "tty",
        "full",
        "pending",
        "questions",
    ):
        base = SRC / "gpu" / sub
        if not (base / "build").exists():
            continue
        file = {
            "rollback": "rollback.jsonl",
            "effects": "card.jsonl",
            "run": "run-card.jsonl",
        }.get(sub, f"gpu/{sub}/results.jsonl")
        raw = rows(file) if (SRC / file).exists() else []
        receipt = base / "passed"
        success = receipt.exists() and (base / "diagnostic.log").read_bytes() == b""
        gpu.append(
            {
                "group": sub,
                "build": (base / "build").read_text().split()[0],
                "passed": success,
                "rows": len(raw),
                "sha256": digest(read(file).encode()) if raw else None,
            }
        )
        if sub not in ("effects", "run"):
            save(sub + ".jsonl", raw)
    save("gpu.jsonl", gpu)


if __name__ == "__main__":
    collect()
