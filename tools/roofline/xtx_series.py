"""Run ten cold RF and ten code endpoints with fresh guarded workers after the pilots."""

import argparse
import json
import os
import signal
import sys
import time
from contextlib import ExitStack
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import xtx_guard as guard
import xtx_review
from xtx_context import digest, run, write
from xtx_guard import require


def plan(build, model, port):
    # Alternate which workload runs first. No prompt or worker is shared.
    sequence = [
        f"{i:02}-{w}"
        for i in range(1, 11)
        for w in (("rf", "code") if i % 2 else ("code", "rf"))
    ]
    return {
        "runs": sequence,
        "build": digest(build),
        "port": port,
        "model": [
            [str(p), p.stat().st_size, p.stat().st_mtime_ns]
            for p in (
                model,
                model.with_name(model.name.replace("00001-of", "00002-of")),
            )
        ],
        "scripts": {
            p.name: digest(p)
            for p in [
                Path(__file__).with_name(k + ".py")
                for k in (
                    "xtx_context",
                    "xtx_guard",
                    "xtx_profile",
                    "xtx_series",
                    "xtx_review",
                    "kv_capture",
                    "kv_report",
                    "sensors",
                )
            ]
            + [
                Path("docs/kv-sweep-endpoint.csv"),
                Path("tools/context_probe.py"),
                Path("tools/long_quality.py"),
            ]
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--build", type=Path, required=True)
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--port", type=int, default=18349)
    args = parser.parse_args()
    args.model = args.model.resolve(strict=True)
    args.build = args.build.resolve(strict=True)
    require(args.model.name.endswith("UD-IQ4_XS-00001-of-00002.gguf"), "wrong model")

    def stop(*_):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, stop)
    os.umask(0o077)
    args.out.mkdir(parents=True, exist_ok=True)
    manifest = args.out / "series.json"
    frozen = plan(args.build, args.model, args.port)
    if manifest.exists():
        require(
            json.loads(manifest.read_text()) == frozen, "series configuration changed"
        )
    else:
        write(manifest, frozen)
        manifest.chmod(0o400)
    accepted = []
    for start in range(0, len(frozen["runs"]), 2):
        # Keep each counterbalanced pair adjacent on the board. Recheck all
        # budgets from scratch after each unload. Yield the lock between pairs.
        with ExitStack() as stack:
            locked = False
            for name in frozen["runs"][start : start + 2]:
                done = [
                    p
                    for p in args.out.glob(name + "-*")
                    if (p / "success.json").exists()
                ]
                require(len(done) <= 1, "duplicate completed attempt")
                if not done:
                    path = args.out / f"{name}-{time.time_ns()}"
                    require(
                        frozen == plan(args.build, args.model, args.port),
                        "series files changed",
                    )
                    path.mkdir()
                    try:
                        if not locked:
                            stack.enter_context(guard.reserve())
                            locked = True
                        dev = guard.preflight(path, args.model)
                        job = argparse.Namespace(
                            **(
                                vars(args)
                                | {
                                    "out": path,
                                    "action": name.split("-")[1],
                                    "phase": None,
                                    "ctx": 524288,
                                    "hot": 90112,
                                    "tokens": 500000,
                                    "pages": 280,
                                    "timeout": 1200,
                                }
                            )
                        )
                        run(job, dev)
                    except BaseException as e:
                        write(path / "failure.json", {"reason": repr(e)})
                        raise
                else:
                    path = done[0]
                row = xtx_review.read(path)
                require(
                    row["build"] == frozen["build"]
                    and row["workload"] == name.split("-")[1],
                    "unexpected build or workload",
                )
                accepted.append(path)
                print(name, row["ttft_s"], row["min_free_mib"], flush=True)
    summary = xtx_review.report(accepted, 10)
    if not (args.out / "summary.json").exists():
        write(args.out / "summary.json", summary)


if __name__ == "__main__":
    main()
