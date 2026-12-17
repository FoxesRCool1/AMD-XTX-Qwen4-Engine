"""Stop a single supervised test on an explicit fault or a prolonged driver wait."""
from pathlib import Path
from manifest import command
import re
import subprocess
import time


FAULT = re.compile(
    r"device[_ ]?lost|GPU reset|\bring .*tim(?:e|ed) ?out|"
    r"amdgpu.*(?<![a-z])(?:page[_ ]?)?(?:faults?|hangs?|hung)(?![a-z])", re.I)
RESERVATION = {"amdttm_bo_vm_reserve", "amddrm_exec_lock_obj",
               "ttm_bo_vm_reserve", "drm_exec_lock_obj"}


def record_fault(out, stamp, worker_log, meta):
    args = ("journalctl", "-q", "-k", "--no-pager")
    kernel = command(*args, "--since", f"@{int(stamp.timestamp())}")
    # An empty interval is meaningful only if we can actually see kernel entries.
    readable = kernel is not None and bool(kernel or command(*args, "-n", "1"))
    meta["kernel_log"] = "readable" if readable else "unknown"
    if kernel:
        (out / "kernel.log").write_text(kernel)
    fault = bool(FAULT.search(worker_log) or FAULT.search(kernel or ""))
    meta["fault"] = fault if fault or readable else None
    if meta.get("suspected_stall"):
        meta["outcome"] = "stop-after-suspected-stall"
    if fault:
        meta["outcome"] = "stop-after-fault"


class Watchdog:
    def __init__(self):
        self.start = self.since = time.monotonic()
        self.previous = None

    def check(self, worker, meta, timeout):
        now = time.monotonic()
        if now - self.start >= timeout:
            raise TimeoutError("benchmark timed out")
        if now - self.start < 30:
            return
        current = wait_state(worker.pid)
        if not current or current != self.previous:
            self.previous, self.since = current, now
        elif now - self.since >= 90:
            meta["suspected_stall"] = dict(**current, seconds=now-self.since)
            raise TimeoutError("unchanged driver wait and DRM counters. Stop testing")


def wait_state(pid):
    """Linux may hide fdinfo or wchan. Missing evidence cannot establish a stall."""
    root = Path("/proc") / str(pid)
    try:
        # Only the supervisor samples the worker's Linux wait channels.
        waits = {p.parent.name: p.read_text().strip() for p in (root / "task").glob("*/wchan")}
        blocked = {k: v for k, v in waits.items() if v in RESERVATION}
        if not blocked:
            return None
        counters = set()
        for path in (root / "fdinfo").glob("*"):
            counters.update(re.findall(r"^drm-engine-[^:]+:\s+\d+ ns$", path.read_text(), re.M))
        if counters:
            return dict(waits=blocked, engines=sorted(counters))
    except OSError:
        return None


def wait(child, worker, log, meta, timeout):
    watchdog = Watchdog()
    while True:
        try:
            return child.wait(timeout=2)
        except subprocess.TimeoutExpired:
            if FAULT.search(log.read_text(errors="replace")):
                raise RuntimeError("device fault")
            if worker.poll() is not None and child is not worker:
                raise RuntimeError("worker exited during benchmark")
            watchdog.check(worker, meta, timeout)


def stop(proc):
    if proc.poll() is not None:
        return
    proc.terminate()
    try:
        proc.wait(timeout=30)
    except subprocess.TimeoutExpired:
        proc.kill()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired as e:
            raise RuntimeError(f"PID {proc.pid} still present after KILL. Check the driver") from e
