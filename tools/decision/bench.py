"""Fresh process per length and CPU affinity setting. Include worker IPC and feature construction."""

import json
import os
import subprocess

from common import BIN


def bench(cfg, bundle, threads, lengths):
    if threads not in (1, 2):
        raise ValueError("use one or two logical CPUs")
    cpus = sorted(os.sched_getaffinity(0))[:threads]
    rows = []
    for n in lengths:
        p = subprocess.Popen(
            ["taskset", "-c", ",".join(map(str, cpus)), BIN, "bench", cfg["assets"], bundle, str(n)],
            stdout=subprocess.PIPE,
        )
        _, status, usage = os.wait4(p.pid, 0)
        p.returncode = os.waitstatus_to_exitcode(status)
        if p.returncode:
            raise RuntimeError("benchmark failed")
        result = json.load(p.stdout)
        result.update(
            threads=threads,
            fork_peak_mib=usage.ru_maxrss / 1024,
            extra_peak_mib=result["peak_mib"] - result["initial_mib"],
            cpu_s=usage.ru_utime + usage.ru_stime,
            warmup=100,
            samples=1000,
        )
        rows.append(result)
    return rows
