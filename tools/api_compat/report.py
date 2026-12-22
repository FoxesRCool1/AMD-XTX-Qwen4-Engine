"""Self-contained run records. Only synthetic requests, no environment dump."""

import csv
import hashlib
import json
import subprocess
from collections import Counter
from datetime import datetime, timezone

from checks import CHECKS
from clients import VERSIONS, scenarios
from wire import require

STATUSES = ("PASS", "EXPECTED_REJECT", "FAIL", "BLOCKED", "PENDING", "NOT_APPLICABLE")
LEVELS = ("fixture", "HTTP", "SDK", "XTX")


def now():
    return datetime.now(timezone.utc).isoformat()


def version(root, *args):
    try:
        return subprocess.check_output(
            args, cwd=root, stderr=subprocess.DEVNULL, text=True
        ).strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def write_lines(path, rows):
    with path.open("x", encoding="utf-8") as f:
        for row in rows:
            print(json.dumps(row, ensure_ascii=False), file=f)


def read_lines(path):
    with path.open(encoding="utf-8") as f:
        return [json.loads(line) for line in f]


def sdk_plan():
    return [
        dict(
            language=lang,
            version=version,
            expected=(
                "400 invalid_request_error" if row["name"] == "invalid" else "200"
            ),
            **row,
        )
        for (lang, api), version in VERSIONS.items()
        for row in scenarios(api)
    ]


def begin(root, out, rows, full, sdk):
    write_lines(out / "expected.jsonl", rows)
    write_lines(
        out / "fixture-expected.jsonl",
        [
            {"id": key, "test": name, "expected": expected}
            for key, (name, expected) in CHECKS.items()
        ],
    )
    write_lines(out / "sdk-expected.jsonl", sdk_plan() if sdk else [])
    command = "python3 -B tools/api_compat/run.py"
    if full:
        command += " --full"
    if sdk:
        command += ' --sdk-root "$SDK"'
    changes = version(
        root, "git", "status", "--short", "--", "crates/server", "tools/api_compat"
    )
    manifest = {
        "started": now(),
        "commit": version(root, "git", "rev-parse", "HEAD"),
        "local_changes": bool(changes) if changes is not None else None,
        "rustc": version(root, "rustc", "--version"),
        "command": command,
        "level": "model-free",
        "full": full,
        "sdk": sdk,
        "status": "PENDING",
    }
    save(out, manifest)
    return manifest


def save(out, manifest):
    tmp = out / ".manifest.tmp"
    tmp.write_text(json.dumps(manifest, indent=2) + "\n")
    tmp.replace(out / "manifest.json")


def counts(out):
    data = {}
    for level, prefix in [("fixture", "fixture-"), ("HTTP", ""), ("SDK", "sdk-")]:
        plan = read_lines(out / (prefix + "expected.jsonl"))
        if level == "SDK":
            with (out / "sdk-coverage.csv").open(newline="") as f:
                results = list(csv.DictReader(f))
        else:
            results = read_lines(out / (prefix + "results.jsonl"))

        def key(r):
            return (r.get("language"), r["id"])

        wanted = {key(r) for r in plan}
        seen = {key(r) for r in results}
        require(
            len(wanted) == len(plan) and len(seen) == len(results) and seen <= wanted,
            "unknown or duplicate row",
            level,
        )
        stats = Counter(r["status"] for r in results)
        require(set(stats) <= set(STATUSES), "unknown status", level)
        if wanted != seen:
            stats["PENDING"] += len(wanted - seen)
        data[level] = dict(stats)
    data["XTX"] = {}
    return data


def finish(out, manifest, error):
    for filename in ("fixture-results.jsonl", "results.jsonl"):
        (out / filename).touch(exist_ok=True)
    csv_path = out / "sdk-coverage.csv"
    if not csv_path.exists():
        csv_path.write_text("language,version,id,status,detail\n")
    totals = counts(out)
    kinds = {s for stats in totals.values() for s in stats}
    passed = error is None and kinds <= {"PASS", "EXPECTED_REJECT"}
    status = (
        "PASS"
        if passed
        else "BLOCKED"
        if "BLOCKED" in kinds and "FAIL" not in kinds
        else "FAIL"
    )
    reason = (
        "All selected checks matched."
        if passed
        else f"{error or 'Incomplete run'}. Inspect failing rows and the test log."
    )
    if status == "BLOCKED":
        reason = "A selected SDK dependency is unavailable. See sdk-coverage.csv."
    manifest.update(
        ended=now(),
        counts=totals,
        status=status,
        reason=reason,
        files={
            p.name: hashlib.sha256(p.read_bytes()).hexdigest()
            for p in sorted(out.iterdir())
            if p.is_file() and p.suffix in (".log", ".jsonl", ".csv")
        },
    )
    save(out, manifest)
    intro = f"# API compatibility · {status}\n\nCommit `{manifest['commit']}`. Model-free loopback.\n\n{reason}\n\n"
    report = [
        intro,
        "| Level | " + " | ".join(STATUSES) + " |",
        "| --- |" + " ---: |" * len(STATUSES),
    ]
    for level in LEVELS:
        report.append(
            "| "
            + level
            + " | "
            + " | ".join(str(totals[level].get(s, 0)) for s in STATUSES)
            + " |"
        )
    report.append(
        "\nThe generator and cache counts are scripted. Vision preprocessing runs on the CPU. Hardware acceptance is separate."
    )
    if not manifest["sdk"]:
        report.append("SDKs were not selected. Pass `--sdk-root` to include them.")
    else:
        report.append(
            "See `sdk-coverage.csv` for the observed SDK fields and helper limitations."
        )
    (out / "report.md").write_text("\n".join(report) + "\n")
    (out / "handoff.md").write_text(
        intro
        + "Rerun in a fresh output directory from the repository root.\n\n```sh\n"
        + manifest["command"]
        + "\n```\n"
    )
    if error is None:
        require(passed, "incomplete report", totals)
