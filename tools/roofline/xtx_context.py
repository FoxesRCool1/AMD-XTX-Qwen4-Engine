"""One private, guarded XTX process per long-context check. Run from the repository root."""

import argparse
import csv
import hashlib
import json
import os
import signal
import socket
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import xtx_guard as guard
from kv_capture import probe
from kv_report import digest as fingerprint
from xtx_budget import budget
from xtx_guard import require
from xtx_profile import DEPTHS, client, host_layers, layout, profile, ready


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def write(path, data):
    with path.open("x") as f:
        json.dump(data, f, indent=2, allow_nan=False)
        f.flush()
        os.fsync(f.fileno())


def uploaded_bytes(total_read, ple_bytes):
    # The per-process counter also includes the concurrent PLE prefetch.
    # Subtract its entire size even while that thread is still reading.
    step = 512 << 20
    past = max(0, total_read - ple_bytes - (2 << 30))
    return min(16 << 30, past // step * step)


def advise(file, pid=None, last=0, *, loaded=False):
    """Release only clean upload pages of an otherwise unused first shard."""
    end = 0
    if loaded:
        require(pid, "missing uploader")
        end = file.stat().st_size
    elif pid:
        io = Path(f"/proc/{pid}/io")
        if not io.exists():
            return last
        ple = file.with_name(file.name.replace("00001-of", "00002-of"))
        end = uploaded_bytes(guard.field(io, "rchar"), ple.stat().st_size)
        if end <= last:
            return last
    check = subprocess.run(
        ["fuser", str(file)], capture_output=True, text=True, check=False
    )
    if pid:
        if check.returncode != 0 or check.stdout.split() != [str(pid)]:
            return last
    else:
        require(
            check.returncode == 1 and not check.stdout and not check.stderr,
            "model in use",
        )
    with file.open("rb") as f:
        os.posix_fadvise(f.fileno(), last, end - last, os.POSIX_FADV_DONTNEED)
    return end


def verify_pilot(out, work):
    with Path("docs/kv-sweep-endpoint.csv").open() as f:
        ref = next(row for row in csv.DictReader(f) if row["work"] == work)
    row = json.loads((out / "client.json").read_text())
    require(
        row["ids"] == ref["input_sha"] and row["answer_sha256"] == ref["answer_sha"],
        "archived prompt or response mismatch",
    )
    tokens = [
        r["ids"]
        for r in map(json.loads, (out / "tokens.jsonl").read_text().splitlines())
        if r["prompt_n"] == 500000 and r["ids"]
    ]
    require(
        len(tokens) == 1 and fingerprint(tokens[0]) == ref["tokens_sha"],
        "decode tokens differ",
    )
    rounds = [
        r
        for r in map(json.loads, (out / "rounds.jsonl").read_text().splitlines())
        if r["prompt_n"] == 500000
    ]
    stable = [
        {k: v for k, v in r.items() if not k.endswith("_ms") and k != "t"}
        for r in rounds
    ]
    require(
        rounds[0]["pos"] == 499999 and fingerprint(stable) == ref["rounds_sha"],
        "MTP rounds differ",
    )
    require(
        row["stop"] == "stop" and row["timings"]["ckpt_n"] == 245,
        "incomplete cold response",
    )
    warm = json.loads((out / "warm.json").read_text())
    require(
        warm["stop"] == "stop" and warm["timings"]["cache_n"] >= 500000,
        "incomplete warm response",
    )


def extra_layer(args, plan, total, used):
    """Price a different placement on the same heaps. Never start it implicitly."""
    snapshot = args.out / "heaps.json"
    write(snapshot, plan["snapshot"])
    other = argparse.Namespace(**(vars(args) | {"host_layers": 9}))
    env, _, cmd = profile(other)
    cmd.extend(["--print-plan", "--heap-snapshot", str(snapshot)])
    try:
        with (args.out / "alternative.log").open("x") as err:
            alt = json.loads(subprocess.check_output(cmd, env=env, stderr=err))
        write(args.out / "alternative.json", alt)
        guard.validate(alt, total, used, args.ctx, args.hot, 9)
        if args.ctx > 524288:
            detail = budget(
                alt, args.tokens or args.ctx - 1, args.pages, 4294967295, 4294967292
            )
            require(
                min(detail[k + "_budget_margin"] for k in ("device", "ram", "host"))
                >= 0,
                "no margin",
            )
    except (subprocess.CalledProcessError, ValueError, RuntimeError):
        return None
    return "The same window fits this snapshot with --host-layers 9. Recheck at launch."


def select_profile(args, dev):
    """Retry only automatic V7 admission, without changing placement or context."""
    out = args.out
    env, settings, cmd = profile(args)
    with (out / "plan.log").open("a") as err:
        plan = json.loads(
            subprocess.check_output(cmd + ["--print-plan"], env=env, stderr=err)
        )
    total = int(guard.read(dev / "mem_info_vram_total"))
    used = int(guard.read(dev / "mem_info_vram_used"))
    try:
        head = guard.validate(plan, total, used, args.ctx, args.hot, host_layers(args))
    except RuntimeError as err:
        short = str(err).startswith("VRAM short by")
        if (
            args.action == "serve"
            and args.xtx_prefill is None
            and (short or str(err) in ("wrong batch", "context does not fit"))
        ):
            write(out / "v7-plan.json", plan)
            print(f"V7 preflight: {err}. Rechecking with V7 off.", flush=True)
            return select_profile(
                argparse.Namespace(**(vars(args) | {"xtx_prefill": False})), dev
            )
        write(out / "plan.json", plan)
        if host_layers(args) == 8 and short:
            suggestion = extra_layer(args, plan, total, used)
            if suggestion:
                raise RuntimeError(f"{err}. {suggestion}") from err
        raise
    write(out / "plan.json", plan)
    return env, settings, cmd, plan, head


def run(args, dev):
    out = args.out
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", args.port))
    env, settings, cmd, plan, head = select_profile(args, dev)
    if args.ctx > 524288:
        # Limits from the local NAVI31 Vulkan probe. The 2 GiB engine arena
        # limit is stricter than either descriptor or allocation limit.
        detail = budget(
            plan, args.tokens or args.ctx - 1, args.pages, 4294967295, 4294967292
        )
        write(out / "capacity-plan.json", detail)
        require(
            detail["host_budget_margin"] >= 0 and detail["ram_budget_margin"] >= 0,
            "insufficient memory for staging and a live generation",
        )
        require(
            plan["buffers"]["slots_per_cache"] == 2048, "wrong decode promotion cache"
        )
    advise(args.model)
    cmd.extend(
        [
            "--host",
            "127.0.0.1",
            "--port",
            str(args.port),
            "--preload",
            "--round-log",
            str(out / "rounds.jsonl"),
            "--test-token-log",
            str(out / "tokens.jsonl"),
        ]
    )
    if args.action == "serve":
        del cmd[cmd.index("--round-log") :]
    # Each invocation uses a fresh directory. A missing success marker means
    # interrupted or rejected, even if a partial reply survived.
    manifest = out / "manifest.json"
    files = [
        args.build,
        Path(__file__),
        Path(guard.__file__),
        Path(__file__).with_name("xtx_profile.py"),
        Path(__file__).with_name("xtx_budget.py"),
        Path(__file__).with_name("kv_capture.py"),
        Path(__file__).with_name("kv_continue.py"),
        Path(probe.__file__),
        Path(client(args)[2]),
    ]
    write(
        manifest,
        {
            "action": args.action,
            "tokens": args.tokens,
            "phase": args.phase,
            "test": client(args) if args.action != "serve" else None,
            "revision": subprocess.check_output(
                ["git", "rev-parse", "HEAD"], text=True
            ).strip(),
            "vram_bytes": int(guard.read(dev / "mem_info_vram_total")),
            "timeout": args.timeout,
            "env": settings,
            "command": cmd,
            "hashes": {str(p): digest(p) for p in files},
            "pci": dev.name,
            "headroom": head,
            "reserve": guard.RESERVE,
            "seed": 1,
            "temperature": 0,
        },
    )
    manifest.chmod(0o400)
    print(manifest, "headroom", head, flush=True)
    start = int(time.time())
    initial = guard.page_out()
    api = probe.Local(args.port)
    child = None
    last = 0
    with (out / "server.log").open("x") as log:
        begin = time.monotonic()
        server = subprocess.Popen(cmd, env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            for _ in guard.watch(
                server, out, dev, start, begin + args.timeout, initial
            ):
                if not child:
                    last = advise(args.model, server.pid, last)
                    if not ready(api, args, write):
                        require(time.monotonic() - begin < 90, "load timed out")
                        continue
                    # The first shard is upload-only. Once fully loaded, the
                    # trailing pages no longer need to compete with host KV.
                    last = advise(args.model, server.pid, last, loaded=True)
                    write(
                        out / "load.json",
                        {"seconds": time.monotonic() - begin, "advised": last},
                    )
                    require(
                        f"sweep layout requested_pages={args.pages} effective_pages={args.pages} pool_bytes={args.pages * 2048 * 1088}"
                        in (out / "server.log").read_text(),
                        "incorrect sweep layout",
                    )
                    fast = settings.get("PF_XTX_PREFILL", "1") == "1"
                    if fast:
                        require(
                            "engine: XTX prefill enabled (2048/8192, F16)"
                            in (out / "server.log").read_text(),
                            "requested XTX prefill did not activate",
                        )
                    else:
                        require(
                            "engine: XTX prefill enabled"
                            not in (out / "server.log").read_text(),
                            "unexpected XTX prefill activation",
                        )
                    if args.action == "serve":
                        print(f"ready on http://127.0.0.1:{args.port}", flush=True)
                        child = server
                    else:
                        child = subprocess.Popen(client(args))
                elif child.poll() is not None:
                    require(child.returncode == 0, "client failed")
                    break
            else:
                raise RuntimeError(f"server exited early ({server.returncode})")
        finally:
            if child is not None and child is not server and child.poll() is None:
                child.terminate()
                child.wait()
            if server.poll() is None:
                server.terminate()
            server.wait()
            guard.kernel(out, start)
    require(
        server.returncode == 0
        and "released all tracked buffers" in (out / "server.log").read_text(),
        "unclean shutdown",
    )
    if args.action in ("rf", "code"):
        verify_pilot(out, args.action)
    write(
        out / "success.json",
        {"seconds": time.monotonic() - begin, "swap_bytes": guard.page_out() - initial},
    )


def main():
    arg = argparse.ArgumentParser(description=__doc__)
    arg.add_argument(
        "--xtx-prefill",
        action=argparse.BooleanOptionalAction,
        help="require V7 or disable it (serve defaults to auto, tests to off)",
    )
    arg.add_argument(
        "--host-layers",
        type=int,
        choices=[8, 9],
        default=8,
        help="host expert layers (8 for historical controls, 9 for additional VRAM headroom)",
    )
    arg.add_argument(
        "--fixed-experts",
        action="store_true",
        help="keep the original host expert addresses throughout decode",
    )
    arg.add_argument("--out", type=Path, required=True)
    arg.add_argument("--build", type=Path, required=True)
    arg.add_argument("--model", type=Path, required=True)
    arg.add_argument("--port", type=int, default=18349)
    arg.add_argument(
        "--action",
        choices=["rf", "code", "continuation", "tools", "cancel", "serve", "capacity"],
        required=True,
    )
    arg.add_argument("--timeout", type=int, default=1200)
    arg.add_argument("--reference", type=Path)
    arg.add_argument(
        "--phase", choices=["queued", "decode", "batch", "handoff", "late"]
    )
    arg.add_argument("--tokens", type=int, choices=DEPTHS)
    arg.add_argument("--pages", type=int, choices=[256, 280], default=280)
    arg.add_argument("--ctx", type=int, choices=[524288, 786432, 1048576])
    args = arg.parse_args()
    if (args.action == "capacity") != (args.tokens is not None):
        arg.error("--tokens is required only for capacity")
    if args.action != "serve" and args.ctx is not None:
        arg.error("--ctx is for serve only. Tests have fixed window sizes.")
    if args.action == "cancel" and not (args.phase and args.reference):
        arg.error("cancel requires --phase and a 98592-token --reference")
    args.ctx = args.ctx or 524288
    args.tokens = args.tokens or 500000
    layout(args)
    args.build = args.build.resolve(strict=True)
    args.model = args.model.resolve(strict=True)
    require(
        args.model.name.endswith("UD-IQ4_XS-00001-of-00002.gguf"),
        "expected first IQ4_XS shard",
    )
    os.umask(0o077)
    args.out.mkdir(parents=True, exist_ok=False)

    def stop(*_):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, stop)
    try:
        with guard.exclusive(args.out, args.model) as dev:
            run(args, dev)
    except BaseException as e:
        write(args.out / "failure.json", {"reason": repr(e)})
        raise


if __name__ == "__main__":
    main()
