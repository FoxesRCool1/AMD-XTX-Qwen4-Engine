"""Separate operator CLI. Never import development data, tasks or results into the agent process."""

import argparse
import hashlib
import json
import math
import os
import random
import re
import statistics
import subprocess
import sys
import time
from pathlib import Path

FILES = {
    "binary",
    "controller",
    "schema",
    "policy",
    "template",
    "prompt",
    "adapter",
    "grader",
    "pool",
    "limits",
    "runner",
    "allowlist",
}
FOLLOWUPS = {"followup-de", "followup-en"}
SUITES = {"development", "live-rust", "live-cpp", "live-python", "harbor-5"} | FOLLOWUPS
REVIEW = {"consent", "expires", "reviewer", "language", "session", "reference_sha256"}
FLAGS = {"false_yes", "skipped", "correct_abstention"}
MIN_CELL = 10


def sha(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError("missing artifact")
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def read(path, digest=None):
    def unique(items):
        obj = dict(items)
        if len(obj) != len(items):
            raise ValueError("ambiguous JSON")
        return obj

    data = path.read_bytes()
    if digest is not None and hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("unsealed or changed evaluation")
    return json.loads(data, object_pairs_hook=unique)


def create(path, value):
    with path.open("x") as f:
        json.dump(value, f, allow_nan=False, sort_keys=True)


def freeze(root):
    hashes = {name: sha(root / name) for name in sorted(FILES)}
    create(root / "release.json", {"version": 1, "hashes": hashes})
    return sha(root / "release.json")


def allocation(root, count, suite):
    pool = read(root / "pool")
    if not isinstance(pool, list) or len(pool) != count:
        raise ValueError("invalid paired selection")
    keys = {"key", "group", "seed", "candidate_first"}
    sessions = {}
    if suite in FOLLOWUPS:
        keys.update(REVIEW)
    for t in pool:
        if (
            set(t) != keys
            or type(t["candidate_first"]) is not bool
            or type(t["seed"]) is not int
            or t["seed"] < 0
            or any(not isinstance(t[k], str) or not t[k].strip() for k in ("key", "group"))
        ):
            raise ValueError("invalid allocation")
        if suite in FOLLOWUPS and (
            t["consent"] is not True
            or t["language"] != suite.removeprefix("followup-")
            or type(t["expires"]) is not int
            or t["expires"] <= time.time()
            or any(not isinstance(t[k], str) or not t[k].strip() for k in ("reviewer", "session"))
            or sessions.setdefault(t["session"], t["group"]) != t["group"]
            or not re.fullmatch("[0-9a-f]{64}", t["reference_sha256"])
        ):
            raise ValueError("missing current consent or independent reference")
    if len({t["key"] for t in pool}) != count:
        raise ValueError("duplicate keys")
    return pool


def verify(root, expected):
    if sha(root / "release.json") != expected:
        raise ValueError("release digest")
    hashes = {k: sha(root / k) for k in FILES}
    if read(root / "release.json") != {"version": 1, "hashes": hashes}:
        raise ValueError("artifact changed")
    allowed = read(root / "allowlist")
    if (
        set(allowed) != {"suite", "count", "isolated", "overlap", "verifier", "resources_checked"}
        or allowed["suite"] not in SUITES
    ):
        raise ValueError("allowlist")
    if (
        type(allowed["count"]) is not int
        or allowed["count"] < MIN_CELL
        or type(allowed["overlap"]) is not int
        or allowed["overlap"] != 0
        or allowed["isolated"] is not True
        or allowed["verifier"] != "separate"
        or allowed["resources_checked"] is not True
    ):
        raise ValueError("isolation, overlap or cell size")
    if allowed["suite"] != "development":
        # Also required for a site-specific runner. The external operator
        # still approves the release hash and verifies the effective files.
        policy = read(root / "policy")
        if (
            policy.get("approved") is not True
            or policy.get("baseline") != "high"
            or policy.get("candidate_sha256") != hashes["controller"]
            or policy.get("deployment_sha256") != hashes["binary"]
            or policy.get("selection_sha256") != hashes["pool"]
        ):
            raise ValueError("missing or inconsistent approval")
        allocation(root, allowed["count"], allowed["suite"])
    return allowed


def evaluate(root, expected, resume=False):
    allow = verify(root, expected)
    dev = allow["suite"] == "development"
    if resume and not dev:
        raise ValueError("no blind resume")
    work = root / "private"
    work.mkdir(exist_ok=resume)
    if work.is_symlink() or (work / "verified.json").exists():
        raise ValueError("unsafe or completed evaluation")
    # This reviewed operator executable owns selection, sandbox, engine, verification and private logs.
    # No model-produced command is executed here.
    with (work / "runner.log").open("ab") as log:
        subprocess.run(
            [root.resolve() / "runner", "--release", expected, *(["--resume"] if resume else [])],
            cwd=root,
            stdout=log,
            stderr=log,
            check=True,
        )
    verify(root, expected)
    digest = sha(work / "pairs.json")
    check_rows(root, allow, expected, digest)
    create(work / "verified.json", {"release": expected, "pairs": digest})


def check_arm(x, suite):
    keys = {"score", "seconds", "tokens", "failed"}
    if suite in FOLLOWUPS:
        keys.update(FLAGS, {"unnecessary_tools", "visible_ms"})
    if set(x) != keys:
        raise ValueError("invalid result")
    if not all(type(v) in (float, int) and math.isfinite(v) and v >= 0 for v in x.values()):
        raise ValueError("invalid value")
    if (
        type(x["tokens"]) is not int
        or type(x["failed"]) is not int
        or x["failed"] not in (0, 1)
        or x["score"] > 1
        or (suite != "development" and suite != "harbor-5" and x["score"] not in (0, 1))
    ):
        raise ValueError("invalid reward")
    if suite in FOLLOWUPS and (
        any(type(x[k]) is not int or x[k] not in (0, 1) for k in FLAGS)
        or type(x["unnecessary_tools"]) is not int
        or (x["false_yes"] or x["skipped"] or x["failed"])
        and x["score"]
        or x["correct_abstention"]
        and (x["false_yes"] or x["skipped"])
    ):
        raise ValueError("inconsistent follow-up grade")


def check_rows(root, allow, expected, digest=None):
    path = root / "private" / "pairs.json"
    if path.is_symlink() or path.parent.is_symlink() or not path.is_file():
        raise ValueError("unverified result origin")
    rows = read(path, digest)
    if not isinstance(rows, list):
        raise TypeError("invalid result set")
    if len(rows) != allow["count"] or len({r["key"] for r in rows}) != len(rows):
        raise ValueError("incomplete or duplicate pairs")
    for r in rows:
        if set(r) != {"key", "group", "release", "baseline", "candidate"} or r["release"] != expected:
            raise ValueError("incorrect pair")
        if any(not isinstance(r[k], str) or not r[k] for k in ("key", "group")):
            raise ValueError("invalid grouping")
        for arm in ("baseline", "candidate"):
            check_arm(r[arm], allow["suite"])
    if allow["suite"] != "development":
        pool = allocation(root, allow["count"], allow["suite"])
        if {r["key"]: r["group"] for r in rows} != {t["key"]: t["group"] for t in pool}:
            raise ValueError("results do not match frozen allocation")
    return rows


def publish(root, expected):
    allow = verify(root, expected)
    work = root / "private"
    if work.is_symlink() or (work / "verified.json").is_symlink():
        raise ValueError("unverified result origin")
    seal = read(work / "verified.json")
    if (
        set(seal) != {"release", "pairs"}
        or seal["release"] != expected
        or not isinstance(seal["pairs"], str)
    ):
        raise ValueError("unsealed or changed evaluation")
    rows = check_rows(root, allow, expected, seal["pairs"])
    doc = {"protocol": 2, "release": expected, "suite": allow["suite"], "count": len(rows)}
    for arm in ("baseline", "candidate"):
        doc[arm] = {
            k: round(statistics.mean(r[arm][k] for r in rows), 6)
            for k in ("score", "seconds", "tokens", "failed")
        }
        if allow["suite"] in FOLLOWUPS:
            doc[arm].update({k: sum(r[arm][k] for r in rows) for k in FLAGS | {"unnecessary_tools"}})
            latencies = sorted(r[arm]["visible_ms"] for r in rows)
            doc[arm]["visible_ms"] = {
                f"p{p}": latencies[math.ceil(p * len(rows) / 100) - 1] for p in (50, 95)
            }
            doc[arm]["block_direct"] = bool(doc[arm]["false_yes"] or doc[arm]["skipped"])
    doc.update(paired_stats([(r["group"], r["baseline"]["score"], r["candidate"]["score"]) for r in rows]))
    create(root / "aggregate.json", doc)


def paired_stats(pairs):
    """Task-weighted differences, bootstrap whole families and disclose no family IDs."""
    grouped = {}
    for group, baseline, candidate in pairs:
        grouped.setdefault(group, []).append(candidate - baseline)
    diffs = [v for vs in grouped.values() for v in vs]
    doc = {
        "difference": round(statistics.mean(diffs), 6),
        "interval": None,
        "wins": sum(d > 0 for d in diffs),
        "losses": sum(d < 0 for d in diffs),
        "ties": sum(d == 0 for d in diffs),
    }
    if all(a in (0, 1) and b in (0, 1) for _, a, b in pairs):
        doc["both"] = sum(a == b == 1 for _, a, b in pairs)
        doc["neither"] = sum(a == b == 0 for _, a, b in pairs)
    if len(grouped) >= 5 and any(diffs):
        rand = random.Random(407)
        blocks = [(sum(grouped[k]), len(grouped[k])) for k in sorted(grouped)]
        samples = []
        for _ in range(10000):
            b = rand.choices(blocks, k=len(blocks))
            samples.append(sum(v for v, n in b) / sum(n for v, n in b))
        samples.sort()
        doc["interval"] = [round(samples[i], 6) for i in (249, 9749)]
    return doc


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "command", choices=["freeze", "verify-release", "evaluate-private", "publish-aggregate"]
    )
    parser.add_argument("root", type=Path)
    parser.add_argument("--sha256")
    parser.add_argument("--resume", action="store_true")
    args = parser.parse_args()
    if args.command == "freeze":
        print(freeze(args.root))
    elif args.command == "verify-release":
        verify(args.root, args.sha256)
    elif args.command == "evaluate-private":
        evaluate(args.root, args.sha256, args.resume)
    else:
        publish(args.root, args.sha256)


if __name__ == "__main__":
    os.umask(0o077)
    try:
        main()
    except Exception:  # noqa: BLE001 - prevent a private traceback crossing the boundary
        sys.exit("private evaluation failed, inspect operator logs locally")
