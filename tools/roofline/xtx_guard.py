"""Local XTX guard for isolated, automatic-clock long-context experiments."""

import fcntl
import json
import os
import re
import shutil
import subprocess
import time
from collections import deque
from contextlib import contextmanager
from pathlib import Path

from sensors import read, sample

MIB = 1 << 20
RESERVE = (3072 + 64) * MIB
HOST_KEEP = 24 * 1024 * MIB


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def field(path, key):
    for line in Path(path).read_text().splitlines():
        name, value, *_ = line.split()
        if name.rstrip(":") == key:
            return int(value)
    raise RuntimeError(f"missing counter {key}")


def available():
    return field("/proc/meminfo", "MemAvailable") * 1024


def page_out():
    return field("/proc/vmstat", "pswpout") * os.sysconf("SC_PAGE_SIZE")


def check_host(out):
    require(available() >= 46 * 1024 * MIB, "less than 46 GiB available before load")
    require(
        shutil.disk_usage(out).free >= 100 * 1024 * MIB, "less than 100 GiB disk free"
    )
    psi = Path("/proc/pressure/memory").read_text().split()[1]
    require(float(psi.split("=")[1]) <= 0.1, "recent memory pressure")
    root = Path("/sys/fs/cgroup")
    group = root / Path("/proc/self/cgroup").read_text().strip().split("::")[1].lstrip(
        "/"
    )
    while group != root:
        require(
            group.is_relative_to(root) and ".." not in group.parts, "unknown cgroup"
        )
        for name in ("memory.max", "memory.high"):
            limit = (group / name).read_text().strip()
            if limit != "max":
                free = int(limit) - int((group / "memory.current").read_text())
                require(free >= 36 * 1024 * MIB, f"{group}/{name} too small")
        group = group.parent


def check_board(dev):
    require(
        read(dev / "device") == "0x744c" and read(dev / "vendor") == "0x1002",
        "wrong GPU",
    )
    require(
        read(dev / "power_dpm_force_performance_level") == "auto",
        "requires automatic clocks",
    )
    require(int(read(dev / "mem_info_vram_total")) > 25000000000, "requires 24 GB XTX")
    require(int(read(dev / "mem_info_vram_used")) < 3072 * MIB, "XTX already occupied")
    servers = subprocess.run(
        ["pgrep", "-x", "llama-server|crimson-server|amd-engine-serv|llama-swap"],
        check=False,
    )
    require(servers.returncode == 1, "another server or process check failed")
    service = subprocess.run(
        ["systemctl", "--user", "is-active", "--quiet", "llama-swap"], check=False
    )
    require(service.returncode in (3, 4), "active or unknown llama-swap state")


def unused(path):
    check = subprocess.run(["fuser", str(path)], capture_output=True, check=False)
    return check.returncode == 1 and not check.stdout and not check.stderr


@contextmanager
def reserve():
    common = subprocess.check_output(
        ["git", "rev-parse", "--git-common-dir"], text=True
    ).strip()
    target = Path(common).resolve().parent / "target"
    target.mkdir(exist_ok=True)
    with (target / "decision-xtx.lock").open("a") as lock:
        # Queue at the repository-wide lock. Never reuse resource observations
        # taken before a different worker has unloaded its model.
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield


def preflight(out, model):
    """Run inside reserve(), once per new worker."""
    (dev,) = [
        p.resolve()
        for p in Path("/sys/class/drm").glob("card[0-9]*/device")
        if re.fullmatch("card[0-9]+", p.parent.name) and read(p / "device") == "0x744c"
    ]
    check_board(dev)
    # A previous worker may have just released its allocation. Give
    # transient pressure time to subside before measuring the quiet window.
    deadline = time.monotonic() + 90
    while True:
        try:
            check_host(out)
            require(unused(model), "first shard is in use")
            initial = page_out()
            time.sleep(12)
            check_host(out)
            require(page_out() == initial, "recent system swap-out")
            require(unused(model), "first shard is in use")
            break
        except RuntimeError as err:
            if time.monotonic() >= deadline:
                raise
            print(f"Waiting for preflight: {err}", flush=True)
            time.sleep(5)
    check_board(dev)
    return dev


@contextmanager
def exclusive(out, model):
    with reserve():
        yield preflight(out, model)


def validate(plan, total, used, ctx, hot, layers, *, compact=False):
    s, b, need = plan["snapshot"], plan["buffers"], plan["need"]
    require("7900 XTX" in s["name"], "Vulkan adapter mismatch")
    require(
        plan["fits"] and plan["ctx"] == ctx and plan["hot"] == hot,
        "context does not fit",
    )
    require(
        plan["seqs"] == 1 and plan["spec"] == 2 and plan["kv"] == "q8",
        "wrong KV or MTP",
    )
    if compact:
        require(
            ctx == 524288 and hot in (61440, 90112) and layers == 8,
            "wrong compact placement",
        )
        require(b["slots_per_cache"] == 4096, "wrong compact promotion cache")
    require(
        plan["chunk"] == 2048 and plan["batch"] == (16384 if compact else 8192),
        "wrong batch",
    )
    require(plan["layers"] == list(range(layers)), "wrong host placement")
    require(b["host_kv"] == 11 * 1088 * ctx, "incomplete host history")
    # Vulkan BAR may have its own budget but is backed by the same board.
    growth = need["device"] - b["device_keep"] + need["bar"]
    free = min(total - used, s["device"]["free"])
    require(free >= growth + RESERVE, f"VRAM short by {growth + RESERVE - free} bytes")
    require(
        need["bar"] <= s["bar"]["free"] and need["host"] <= s["host"]["free"],
        "heap shortage",
    )
    require(need["ram"] <= s["ram"], "insufficient host RAM")
    return free - growth - RESERVE


class SwapWindow:
    def __init__(self):
        self.samples = deque(maxlen=11)
        self.streak = 0

    def observe(self, value):
        self.streak = (
            self.streak + 1 if self.samples and value > self.samples[-1] else 0
        )
        self.samples.append(value)
        require(
            self.streak < 6 and value - self.samples[0] <= 128 * MIB,
            "sustained swap-out",
        )


def kernel(out, start):
    data = subprocess.check_output(
        ["journalctl", "-k", "--since", f"@{start}", "--no-pager", "--quiet"], text=True
    )
    alerts = [
        line
        for line in data.splitlines()
        if re.search("amdgpu|oom-kill|gpu reset", line, re.IGNORECASE)
    ]
    (out / "kernel.log").write_text("\n".join(alerts))
    require(not alerts, "new kernel warning, inspect kernel.log")


def watch(proc, out, dev, start, deadline, initial_swap):
    (hw,) = [p for p in (dev / "hwmon").iterdir() if read(p / "name") == "amdgpu"]
    total = int(read(dev / "mem_info_vram_total"))
    resets = read(dev / "gpu_reset_counter")
    window = SwapWindow()
    window.observe(initial_swap)
    tick = time.monotonic() + 1
    with (out / "usage.jsonl").open("x") as log:
        while proc.poll() is None:
            now = time.monotonic()
            row = sample(dev, hw)
            path = Path("/proc") / str(proc.pid) / "smaps_rollup"
            try:
                # One page-table walk per sample. Repeated smaps_rollup
                # reads can block the tokenizer's allocation of new mappings.
                memory = {
                    line.split(":")[0]: int(line.split()[1]) * 1024
                    for line in path.read_text().splitlines()
                    if line.startswith(("Rss:", "Swap:", "Pss:"))
                }
                row.update(
                    available=available(),
                    free=field("/proc/meminfo", "MemFree") * 1024,
                    swap_out=page_out(),
                    rss=memory["Rss"],
                    pss=memory["Pss"],
                    swap=memory["Swap"],
                    resets=read(dev / "gpu_reset_counter"),
                )
            except (FileNotFoundError, ProcessLookupError, KeyError) as err:
                # The address space can disappear during process teardown
                # before waitpid reports the exit code. Keep the actual status.
                try:
                    proc.wait(timeout=1)
                except subprocess.TimeoutExpired:
                    raise RuntimeError("lost process accounting") from err
                break
            print(json.dumps(row), file=log, flush=True)
            require(row["resets"] == resets, "reset counter changed")
            require(
                row["power_dpm_force_performance_level"] == "auto", "clock mode changed"
            )
            require(
                total - int(row["mem_info_vram_used"]) >= RESERVE,
                "VRAM reserve breached",
            )
            require(
                row["available"] >= HOST_KEEP and not row["swap"],
                "host reserve or process swap",
            )
            require(
                shutil.disk_usage(out).free >= 100 * 1024 * MIB, "disk reserve breached"
            )
            require(now < deadline, "test deadline exceeded")
            if now >= tick:
                window.observe(row["swap_out"])
                kernel(out, start)
                tick = now + 1
            yield row
            time.sleep(max(0.08, now + 0.25 - time.monotonic()))
