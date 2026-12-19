"""Report visible Linux CPU topology, affinity and resource limits."""

import json
import os
import re
import resource
from dataclasses import asdict, dataclass
from pathlib import Path

from masks import ROOT, groups
from probe import read


def unescape(text):
    return re.sub(r"\\([0-7]{3})", lambda m: chr(int(m[1], 8)), text)


def hierarchy(cgroup, mounts):
    path = next(
        (Path(l[3:]) for l in cgroup.splitlines() if l.startswith("0::/")), None
    )
    if path is None or ".." in path.parts:
        return ()
    paths = []
    for line in mounts.splitlines():
        if " - cgroup2 " not in line:
            continue
        base, mount = (Path(unescape(x)) for x in line.split()[3:5])
        if path.is_relative_to(base):
            leaf = mount / path.relative_to(base)
            if leaf.is_dir():
                paths.append((leaf, mount))
    if not paths:
        return ()
    leaf, mount = max(paths, key=lambda pair: len(pair[0].relative_to(pair[1]).parts))
    return (leaf, *[p for p in leaf.parents if p.is_relative_to(mount)])


def limits(nodes, name):
    # The global unified root has no controller limits. Other missing files
    # (including an isolated mount root) cannot establish unlimited capacity.
    values = []
    for i, p in enumerate(nodes):
        raw = read(p / name)
        if (
            raw is None
            and i
            and i == len(nodes) - 1
            and not (p / "cgroup.type").exists()
        ):
            continue
        if not raw:
            return None
        fields = raw.split()
        try:
            if fields[0] != "max":
                amount = int(fields[0])
                values.append(amount / int(fields[1]) if name == "cpu.max" else amount)
        except (ValueError, IndexError, ZeroDivisionError):
            return None
    return min(values, default="max") if nodes else None


@dataclass(frozen=True)
class Snapshot:
    allowed: tuple
    cores: tuple
    l3: tuple
    kinds: tuple
    flags: tuple
    quota: object
    memory: object
    ram_bytes: int
    rlimits: tuple
    sources: tuple


def nodes():
    return hierarchy(
        read("/proc/self/cgroup") or "", read("/proc/self/mountinfo") or ""
    )


def snapshot(root=ROOT, allowed=None, paths=None):
    cpus = tuple(sorted(os.sched_getaffinity(0) if allowed is None else allowed))
    paths = nodes() if paths is None else paths

    def collect(path):
        try:
            return groups(root, cpus, path)
        except (OSError, ValueError):
            return ()

    cores = collect("topology/thread_siblings_list")
    l3 = (
        collect("cache/index3/shared_cpu_list")
        if all(read(root / f"cpu{c}/cache/index3/level") == "3" for c in cpus)
        else ()
    )
    kinds = tuple(
        sorted(
            {
                read(root / f"cpu{c}/topology/core_type")
                or read(root / f"cpu{c}/cpu_capacity")
                or "unknown"
                for c in cpus
            }
        )
    )
    sets = [
        set(line.split(":", 1)[1].split())
        for line in (read("/proc/cpuinfo") or "").splitlines()
        if line.startswith("flags") and ":" in line
    ]
    flags = tuple(sorted(set.intersection(*sets))) if sets else ()
    rl = tuple(
        (name, resource.getrlimit(getattr(resource, "RLIMIT_" + name)))
        for name in ("AS", "NPROC", "MEMLOCK", "CPU", "NOFILE")
    )
    ram = os.sysconf("SC_PHYS_PAGES") * os.sysconf("SC_PAGE_SIZE")
    return Snapshot(
        cpus,
        cores,
        l3,
        kinds,
        flags,
        limits(paths, "cpu.max"),
        limits(paths, "memory.max"),
        ram,
        rl,
        (
            "sched_getaffinity",
            "sysfs siblings, L3, type/capacity",
            "cpuinfo flag intersection",
            "cgroup2 visible ancestry",
            "sysconf",
            "getrlimit",
        ),
    )


if __name__ == "__main__":
    print(json.dumps(asdict(snapshot()), indent=2))
