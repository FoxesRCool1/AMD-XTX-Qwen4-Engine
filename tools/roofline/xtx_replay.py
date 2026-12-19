"""Compare the tiered reader with an early sweep handoff on the local XTX."""

import argparse
import json
import os
import signal
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import xtx_guard as guard
from kv_capture import RF
from xtx_context import advise, digest, profile, write
from xtx_guard import require

CASE = "decode::prefill::batch::sweep::parity::bounded_handoff"


def check(args, count, path, dev):
    env, settings, cmd = profile(args)
    plan = json.loads(subprocess.check_output(cmd + ["--print-plan"], env=env))
    write(path / "plan.json", plan)
    room = guard.validate(
        plan,
        int(guard.read(dev / "mem_info_vram_total")),
        int(guard.read(dev / "mem_info_vram_used")),
        args.ctx,
        args.hot,
        8,
    )
    advise(args.model)
    # The replay compares an unstaged and a bounded prefix. It sets the stage
    # extension programmatically after poisoning unused storage.
    del settings["PF_STAGE_EXTEND"], env["PF_STAGE_EXTEND"]
    settings.update(PF_KV_COMPARE_N=str(count), PF_KV_HOST_LAYERS="8")
    cmd = [
        str(args.replay),
        "--exact",
        CASE,
        "--ignored",
        "--nocapture",
        "--test-threads=1",
    ]
    manifest = path / "manifest.json"
    write(
        manifest,
        {
            "command": cmd,
            "env": settings,
            "hashes": {
                str(p): digest(p)
                for p in (args.build, args.replay, Path(__file__), Path(guard.__file__))
            },
            "headroom": room,
            "pci": dev.name,
        },
    )
    manifest.chmod(0o400)
    start = int(time.time())
    initial = guard.page_out()
    last = 0
    log = path / "server.log"
    print("compare", count, path, flush=True)
    with log.open("x") as f:
        proc = subprocess.Popen(
            cmd, env=env | settings, stdout=f, stderr=subprocess.STDOUT
        )
        try:
            for _ in guard.watch(
                proc, path, dev, start, time.monotonic() + 1200, initial
            ):
                if last < 16 << 30:
                    last = advise(args.model, proc.pid, last)
        finally:
            if proc.poll() is None:
                proc.terminate()
            proc.wait()
            guard.kernel(path, start)
    data = log.read_text()
    cut = 16384 if count == 32768 else 98304
    print(data[-640:], flush=True)
    require(
        proc.returncode == 0
        and "test result: ok. 1 passed" in data
        and f"sweep ids={RF}" in data
        and f"sweep tiered start={cut} total={count} pages={cut // 2048}" in data
        and "handoff mode=bounded" in data,
        "replay failure",
    )
    write(
        path / "success.json",
        {"count": count, "cut": cut, "swap_bytes": guard.page_out() - initial},
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("model", "build", "replay", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument(
        "counts", nargs="+", type=int, choices=[32768, 131072, 262144, 500000]
    )
    args = parser.parse_args()
    args.ctx, args.hot, args.action = 524288, 90112, "rf"
    os.umask(0o077)

    def stop(*_):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, stop)
    with guard.reserve():
        for count in args.counts:
            path = args.out / f"{count}-{time.time_ns()}"
            path.mkdir(parents=True)
            try:
                check(args, count, path, guard.preflight(path, args.model))
            except BaseException as e:
                write(path / "failure.json", {"reason": repr(e)})
                raise


if __name__ == "__main__":
    main()
