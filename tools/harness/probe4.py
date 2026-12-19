"""Plan and run a fixed local Probe4 experiment. See docs/harness/probe4.md."""

import argparse
import hashlib
import json
import os
import subprocess
import sys
import time
from pathlib import Path

from probe4_cases import ORDER, hashes, questions
from probe4_measure import NA, device, measure
from probe4_worker import Worker, require

ROOT = Path(__file__).resolve().parents[2]
SHARDS = [
    "9ac1d6d207656af457571f7acd06896f0af1a71c40cd14ea1c99d2c1d2bd1832",
    "419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4",
]
PARAMS = {
    "profile": "xtx-128k",
    "depth": 131072,
    "ctx": 262144,
    "variants": 4,
    "suffix": 128,
    "max_replay": 64,
    "warmup": 5,
    "runs": 100,
    "blocks": 2,
    "seed": 11,
}
ARMS = {
    "base": ("base_idle", "base_check"),
    "off": ("off_idle", "off_check"),
    "shadow": ("shared", "during", "after", "single", "serial", "text", "shared_text"),
}
TARGETS = ("shared", "during")
now = time.monotonic_ns


def digest(obj):
    return hashlib.sha256(
        json.dumps(obj, sort_keys=True, allow_nan=False).encode()
    ).hexdigest()


def filehash(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def plan():
    rows = []
    for block in (1, 2):
        for mode, arms in ARMS.items():
            for i in range(-5, 100):
                order = ORDER[(i + 11 + (block - 1) * 12) % 24]
                case = (i + 11) % 12
                for arm in arms if (i + block) % 2 else arms[::-1]:
                    rows.append(
                        {
                            "id": f"{block}/{arm}/{i}",
                            "block": block,
                            "mode": mode,
                            "arm": arm,
                            "load": "check"
                            if arm in ("during", "after", "off_check", "base_check")
                            else "idle",
                            "case": case,
                            "seed": 11,
                            "rep": i,
                            "warmup": i < 0,
                            "order": order,
                        }
                    )
    return {
        "schema": 1,
        "params": PARAMS,
        "device": "7900 XTX",
        "shards": SHARDS,
        "kv": "q8",
        "hot": 106496,
        "chunk": 2048,
        "mtp": 2,
        "seqs": 1,
        "format": "F16",
        "deadline_ns": 300000000,
        "limit_bytes": 209715200,
        "template": "50383841da44f207c2963a785171af043576cd160e905140878537cf72dd4e78",
        "cases": [hashes(questions(i, 29)) for i in range(12)],
        "rows": rows,
    }


def read_plan(path):
    p = json.loads(path.read_text())
    require(digest(p) == digest(plan()), "modified or incomplete plan")
    return p


def block(args):
    p = read_plan(args.plan)
    run = json.loads(args.manifest.read_text())
    key = digest(run)
    require(run["plan"] == digest(p), "manifest mismatch")
    mode = args.mode
    path = args.baseline if mode == "base" else args.candidate
    require(
        all(filehash(ROOT / f) == h for f, h in run["files"].items()), "harness changed"
    )
    require(device()["clock"] == "high", "clock not pinned")
    require(
        all(
            filehash(path / name) == expected
            for name, expected in run["builds"][
                "base" if mode == "base" else "candidate"
            ].items()
        ),
        "worker changed",
    )
    with args.out.open("a") as out:

        def emit(kind, data):
            print(
                json.dumps(
                    {
                        "kind": kind,
                        "manifest": key,
                        "block": args.block,
                        "mode": mode,
                        "data": data,
                    },
                    allow_nan=False,
                ),
                file=out,
                flush=True,
            )

        w = Worker(path / "probe4", 131072, 2, mode == "shadow")
        try:
            emit("worker", dict(w.info, environment=device()))
            require(w.info["format"] == "F16", "wrong prefill")
            base = (
                w.info
                if mode == "base"
                else next(
                    o["data"]
                    for o in map(json.loads, args.out.open())
                    if o["kind"] == "worker"
                    and o["mode"] == "base"
                    and o["block"] == args.block
                )
            )
            require(
                w.info["reference"] == base["reference"],
                "baseline continuation mismatch",
            )
            refs = {}
            if mode == "shadow":
                for case in range(12):
                    for i in (0, 1):
                        r = w.group("reference", case, ORDER[i])
                        emit(
                            "reference",
                            {
                                "case": case,
                                "repeat": i,
                                "group": r,
                                "follow": w.follow(),
                            },
                        )
                        require(
                            refs.setdefault(case, r["scores"]) == r["scores"],
                            "reference drift",
                        )
            for row in p["rows"]:
                if row["block"] != args.block or row["mode"] != mode:
                    continue
                r = measure(w, path / "crimson", row, base, refs)
                emit("group", r)
                require(r["delta"] in (NA, 0), "score mismatch")
                require(r["clock"] == "high", "clock changed")
        finally:
            w.close()


def run(args):
    p = read_plan(args.plan)
    args.out.touch(exist_ok=False)
    folder = args.out.with_suffix(".guard")
    folder.mkdir()
    manifest = folder / "manifest.json"
    device()
    require(
        args.model.name == "Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf", "wrong model"
    )
    other = args.model.with_name(args.model.name.replace("00001-of", "00002-of"))
    require([filehash(f) for f in (args.model, other)] == SHARDS, "shard mismatch")
    builds = {
        k: {b: filehash(path / b) for b in ("crimson", "crimson-server", "probe4")}
        for k, path in [("base", args.baseline), ("candidate", args.candidate)]
    }
    require(builds["base"]["probe4"] != builds["candidate"]["probe4"], "same worker")
    identity = {
        "plan": digest(p),
        "builds": builds,
        "shards": SHARDS,
        "source": "local-xtx",
        "revision": subprocess.check_output(
            ["git", "rev-parse", "HEAD"], text=True, cwd=ROOT
        ).strip(),
        "files": {
            str(f.relative_to(ROOT)): filehash(f)
            for glob in [
                "tools/harness/probe4*.py",
                "crates/engine/examples/probe4*.rs",
                "crates/engine/examples/probe4/*.rs",
            ]
            for f in ROOT.glob(glob)
        },
        "diff": hashlib.sha256(
            subprocess.check_output(["git", "diff", "HEAD"], cwd=ROOT)
        ).hexdigest(),
    }
    manifest.write_text(json.dumps(identity, indent=2))
    with args.out.open("a") as out:
        print(json.dumps({"kind": "manifest", "data": identity}), file=out)
    for b in (1, 2):
        for mode in ARMS:
            dest = folder / f"{b}-{mode}"
            path = args.baseline if mode == "base" else args.candidate
            print(f"Block {b} {mode}", flush=True)
            env = dict(
                os.environ,
                HARNESS_CLI=str(path / "probe4"),
                PF_MAX_TOK="2048",
                PF_F16="1",
                PROBE4_MODEL=str(args.model),
            )
            subprocess.run(
                [
                    "bash",
                    "tools/decision/xtx.sh",
                    "native",
                    dest,
                    sys.executable,
                    "-B",
                    Path(__file__).resolve(),
                    "_block",
                    "--mode",
                    mode,
                    "--block",
                    str(b),
                    "--manifest",
                    manifest,
                    "--plan",
                    args.plan,
                    "--baseline",
                    args.baseline,
                    "--candidate",
                    args.candidate,
                    "--out",
                    args.out,
                ],
                env=env,
                cwd=ROOT,
                check=True,
            )
            require((dest / "diagnostic.log").read_text() == "", "GPU fault")
            with args.out.open("a") as out:
                print(
                    json.dumps(
                        {
                            "kind": "release",
                            "block": b,
                            "mode": mode,
                            "manifest": digest(identity),
                            "data": device(),
                        }
                    ),
                    file=out,
                )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="cmd", required=True)
    for cmd in ("plan", "run", "_block"):
        sub = subs.add_parser(cmd)
        sub.add_argument("--out", type=Path, required=True)
        if cmd == "plan":
            for k, v in PARAMS.items():
                sub.add_argument(
                    "--" + k.replace("_", "-"), type=type(v), required=True, choices=[v]
                )
        else:
            for k in (
                "plan",
                "baseline",
                "candidate",
                "model" if cmd == "run" else "manifest",
            ):
                sub.add_argument(
                    "--" + k, type=lambda x: Path(x).resolve(strict=True), required=True
                )
        if cmd == "_block":
            sub.add_argument("--mode", choices=ARMS, required=True)
            sub.add_argument("--block", type=int, choices=(1, 2), required=True)
    args = parser.parse_args()
    args.out = args.out.absolute()
    if args.cmd == "plan":
        with args.out.open("x") as out:
            json.dump(plan(), out)
    elif args.cmd == "run":
        run(args)
    else:
        require(
            os.environ.get("DECISION_START")
            and os.environ.get("PROBE4_MODEL") == os.environ.get("AMD_ENGINE_MODEL"),
            "requires local guard",
        )
        block(args)


if __name__ == "__main__":
    main()
