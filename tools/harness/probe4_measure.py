"""Measure the controller interval and whole-device memory usage."""

import itertools
import platform
import threading
import time
from pathlib import Path

from probe4_check import check
from probe4_worker import require

DEVICE = Path("/sys/class/drm/card1/device")
CLOCK = "power_dpm_force_performance_level"
NA = "not_applicable"
now = time.monotonic_ns


def device():
    require(
        DEVICE.resolve().name == "0000:03:00.0"
        and "PCI_ID=1002:744C" in (DEVICE / "uevent").read_text(),
        "wrong DRM device",
    )
    return dict(
        pci=DEVICE.resolve().name,
        clock=(DEVICE / CLOCK).read_text().strip(),
        kernel=platform.release(),
        host_available_kib=int(
            next(
                l.split()[1]
                for l in Path("/proc/meminfo").read_text().splitlines()
                if l.startswith("MemAvailable:")
            )
        ),
        **{
            k: int((DEVICE / k).read_text())
            for k in ("mem_info_vram_total", "mem_info_vram_used", "mem_info_gtt_used")
        },
        **{
            k: int(next(DEVICE.glob("hwmon/*/" + k)).read_text())
            for k in ("temp1_input", "power1_cap")
        },
    )


class Monitor:
    def __init__(self):
        self.stop = threading.Event()
        self.samples = []
        self.thread = threading.Thread(target=self.sample)

    def take(self):
        v = int((DEVICE / "mem_info_vram_used").read_text())
        self.samples.append((now(), v))

    def sample(self):
        while not self.stop.wait(0.001):
            self.take()

    def __enter__(self):
        self.take()
        self.thread.start()
        return self

    def __exit__(self, *args):
        self.stop.set()
        self.thread.join()
        self.take()

    def data(self, group):
        samples = self.samples
        if isinstance(group, dict):
            lo = group["start_ns"]
            hi = lo + group.get("elapsed_ns", group["release_ns"] - lo)
            start = max(i for i, (t, _) in enumerate(samples) if t <= lo)
            end = next(i for i, (t, _) in enumerate(samples) if t >= hi)
            samples = samples[start : end + 1]
        t, v = zip(*samples)
        return {
            "before": v[0],
            "peak": max(v),
            "after": v[-1],
            "samples": len(v),
            "gap_ns": max(b - a for a, b in itertools.pairwise(t)),
        }


def peak(warm, baseline, receipts, driver):
    persistent = max(0, warm["bytes"] - baseline["bytes"])
    alloc = persistent + max(
        0, max(r["peak"] for r in receipts) - receipts[0]["before"]["bytes"]
    )
    card = max(0, warm["driver"] - baseline["driver"]) + max(
        0, driver["peak"] - driver["before"]
    )
    return max(alloc, card)


def measure(w, cli, row, base, refs):
    arm = row["arm"]
    op = "shared" if arm in ("during", "after") else arm

    def work():
        return w.group(op, row["case"], row["order"])

    turn = now()
    with Monitor() as mon:
        tool = NA
        group = NA
        if row["load"] == "check":
            tool, group = check(
                cli,
                500,
                work if arm == "during" else None,
                w.cancel if arm == "during" else None,
            )
        if row["mode"] == "shadow" and arm != "during":
            group = work()
    next_main = now()
    follow = w.follow()
    end = now()
    driver = mon.data(group)
    extra = NA
    delta = NA
    if group is not None and group != NA and not group.get("aborted"):
        extra = peak(w.info["warm"], base["warm"], group["receipts"], driver)
        if group["scores"]:
            ref = refs[row["case"]]
            delta = max(
                abs(x - y)
                for k, z in group["scores"].items()
                for x, y in zip(z, ref[k])
            )
    rss = next(
        x
        for x in Path(f"/proc/{w.p.pid}/status").read_text().splitlines()
        if x.startswith("VmRSS")
    )
    return dict(
        row,
        group=group if group is not None else NA,
        tool=tool,
        driver=driver,
        peak_extra_bytes=extra,
        turn_start_ns=turn,
        next_main_ns=next_main,
        end_ns=end,
        follow=follow,
        delta=delta,
        rss_kib=int(rss.split()[1]),
        clock=(DEVICE / CLOCK).read_text().strip(),
    )
