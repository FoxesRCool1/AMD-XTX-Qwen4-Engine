"""Measure Qwen4 input parity on CPU up to the HTTP job boundary."""

import argparse
import difflib
import hashlib
import json
import os
import subprocess
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from lq2_cases import FROZEN, ROOT, SPLITS, suite
from lq2_reference import EVIDENCE, Reference, prepare, wire


def first(a, b):
    """First differing zero-based offset, including a pure length change."""
    if a == b:
        return None
    for i, (x, y) in enumerate(zip(a, b)):
        if x != y:
            return i
    return min(len(a), len(b))


def measure(request, native, capture):
    group, name = native["group"], native["name"]
    if request["name"] != name or capture["name"] != name:
        raise ValueError(f"misaligned capture at {group}/{name}")
    rendered = capture["rendered"].encode()
    original = "".join(s[0] for s in request["segments"]).encode()
    worker, ids = capture["worker"], native["ids"]
    segmented = capture["segmented"] if capture["segmented"] is not None else worker
    worker_hash = suite.ids_hash(worker)
    row = {
        "group": group,
        "name": name,
        "request": suite.sha(wire(request["body"])),
        "rendered": suite.sha(rendered),
        "ids": worker_hash,
        "tokens": len(worker),
        "byte_at": first(rendered, original),
        "token_at": first(worker, ids),
        "segmented": segmented == ids,
        "whole": capture["whole"],
        "flat_worker": native["flat_hash"] == worker_hash,
        "flat_native": native["flat_hash"] == suite.ids_hash(ids),
        "compat": capture["compat"],
        "previous_hits": capture["previous_hits"],
        "span_hits": capture["span_hits"],
        "ple": capture["ple"],
    }
    if group in SPLITS:
        frozen = native["frozen"]
        if any(
            row[key] != frozen[key] for key in ("request", "ids", "tokens", "rendered")
        ):
            raise ValueError(f"{group}/{name} drifted from LQ1")
    elif group != "agent":
        row["body"] = request["body"]
    else:
        matches = difflib.SequenceMatcher(None, worker, ids, autojunk=False)
        row["edits"] = [
            {
                "worker_at": i,
                "native_at": k,
                "worker": worker[i:j],
                "native": ids[k:end],
            }
            for op, i, j, k, end in matches.get_opcodes()
            if op != "equal"
        ]
    if row["byte_at"] is not None:
        row["reference_bytes"] = suite.sha(original)
        n = row["byte_at"]
        row["byte_diff"] = [
            s[n : n + 24].decode(errors="replace") for s in (rendered, original)
        ]
    if row["token_at"] is not None:
        row["reference_ids"] = suite.ids_hash(ids)
        row["reference_tokens"] = len(ids)
        n = row["token_at"]
        row["token_diff"] = [s[n : n + 6] for s in (worker, ids)]
    if segmented != ids:
        row["segmented_hash"] = suite.ids_hash(segmented)
    return row


def summarize(rows):
    groups = Counter(r["group"] for r in rows)
    if (
        len(rows) != 542
        or groups["agent"] != 3
        or any(groups[k] != v for k, v in SPLITS.items())
        or len({(r["group"], r["name"]) for r in rows}) != len(rows)
    ):
        raise ValueError("incomplete or duplicated input set")

    def stats(rs):
        return {
            "n": len(rs),
            "bytes": sum(r["byte_at"] is None for r in rs),
            "ids": sum(r["token_at"] is None for r in rs),
            "rust_segmented": sum(r["segmented"] for r in rs),
            "flat_worker": sum(r["flat_worker"] for r in rs),
            "native_flat": sum(r["flat_native"] for r in rs),
            "rust_whole": sum(r["whole"] for r in rs),
            "compat_checked": sum(r["compat"] is not None for r in rs),
            "compat_equal": sum(r["compat"] is True for r in rs),
            "cache_hits": sum(r["span_hits"] for r in rs),
            "warm_requests": sum(r["span_hits"] > 0 for r in rs),
            "ple_checked": sum(r["ple"][0] for r in rs),
            "reset_changed": sum(r["ple"][1] for r in rs),
        }

    direct = [
        r
        for r in rows
        if r["group"] not in SPLITS and r["group"] not in ("continuation", "agent")
    ]
    results = {k: stats([r for r in rows if r["group"] == k]) for k in groups}
    results["lq1"] = stats([r for r in rows if r["group"] in SPLITS])
    results["probes_native"] = stats(direct)
    results["total"] = stats(rows)
    return results


def report(work):
    with (
        (work / "requests.jsonl").open("rb") as a,
        (work / "native.jsonl").open("rb") as b,
        (work / "worker.jsonl").open("rb") as c,
    ):
        rows = [
            measure(*map(json.loads, triple)) for triple in zip(a, b, c, strict=True)
        ]
    totals = summarize(rows)
    with (work / "cases.jsonl").open("xb") as f:
        for row in rows:
            f.write(wire(row) + b"\n")
    totals["embedded_sha256"] = suite.sha((work / "embedded.jinja").read_bytes())
    (work / "summary.json").write_text(json.dumps(totals, indent=2) + "\n")
    for group in ("lq1", "agent", "probes_native", "continuation", "total"):
        print(group, totals[group])


def check_native(work):
    rows = [
        json.loads(line) for line in (work / "cases.jsonl").read_bytes().splitlines()
    ]
    originals = [
        json.loads(line)
        for line in (EVIDENCE / "cases.jsonl").read_bytes().splitlines()
    ]
    for row, original in zip(rows, originals, strict=True):
        label = f"{row['group']}/{row['name']}"
        if any(row[k] != original[k] for k in ("group", "name", "request")):
            raise ValueError(f"{label} changed the input set")
        if (
            row["byte_at"] is not None
            or row["token_at"] is not None
            or not row["segmented"]
        ):
            raise ValueError(f"{label} failed native parity")
        for actual, ref in [("ids", "reference_ids"), ("rendered", "reference_bytes")]:
            if row[actual] != original.get(ref, original[actual]):
                raise ValueError(
                    f"{label} differs from the frozen reference in {actual}"
                )
        if original["span_hits"] and not row["span_hits"]:
            raise ValueError(f"{label} no longer exercises cache reuse")


def verify_model():
    first_shard = Path(os.environ["AMD_ENGINE_MODEL"]).resolve()
    for i, meta in enumerate(json.loads((FROZEN / "model.json").read_text())):
        path = first_shard.parent / meta["file"]
        if i == 0 and first_shard != path:
            raise ValueError("expected LQ1 first shard")
        with path.open("rb") as f:
            if hashlib.file_digest(f, "sha256").hexdigest() != meta["sha256"]:
                raise ValueError(f"wrong model {path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "reference", type=Path, help="local directory of verified upstream files"
    )
    parser.add_argument("work", type=Path, help="new scratch directory for this run")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--native",
        action="store_true",
        help="enable native Qwen4 input and require exact worker and rendered parity",
    )
    mode.add_argument(
        "--check",
        action="store_true",
        help="require exact frozen findings, including known failures",
    )
    args = parser.parse_args()
    work = args.work.resolve()
    work.mkdir()
    verify_model()
    prepare(Reference(args.reference.resolve()), work)
    subprocess.run(
        [
            "cargo",
            "test",
            "--release",
            "--locked",
            "--offline",
            "-p",
            "server",
            "--test",
            "http",
            "--",
            "lq2::capture",
            "--ignored",
            "--exact",
            "--nocapture",
        ],
        cwd=ROOT,
        env=dict(
            os.environ,
            LQ2_DIR=str(work),
            LQ2_NATIVE=str(int(args.native)),
            AMD_ENGINE_MODEL=str(Path(os.environ["AMD_ENGINE_MODEL"]).resolve()),
        ),
        check=True,
    )
    report(work)
    if args.native:
        check_native(work)
    if args.check:
        for file in ("cases.jsonl", "summary.json"):
            if (work / file).read_bytes() != (EVIDENCE / file).read_bytes():
                raise SystemExit(f"{file} differs from LQ2 baseline")


if __name__ == "__main__":
    main()
