"""Generate masks from allowed siblings only. L3 interleaving is an explicit control."""

import os
from pathlib import Path

ROOT = Path("/sys/devices/system/cpu")


def expand(spec):
    result = set()
    for part in spec.strip().split(","):
        a, dash, b = part.partition("-")
        if not a.isdigit() or (dash and not b.isdigit()) or int(b or a) < int(a):
            raise ValueError(f"bad CPU list {spec}")
        result.update(range(int(a), int(b or a) + 1))
    return result


def groups(root, allowed, file="topology/thread_siblings_list"):
    result = {}
    seen = set()
    for cpu in sorted(allowed):
        siblings = frozenset(expand((root / f"cpu{cpu}" / file).read_text()))
        if cpu not in siblings or (siblings not in result and seen & siblings):
            raise ValueError(f"inconsistent groups for cpu{cpu}")
        result.setdefault(siblings, []).append(cpu)
        seen.update(siblings)
    return tuple(tuple(row) for row in result.values())


def profiles(rows, domains=()):
    for n in (2, 4, 6, 8, 16):
        for width in (1, 2):
            valid = [row[:width] for row in rows if len(row) >= width]
            if len(valid) < n:
                continue
            name = f"{n}C{n * width}T"
            clustered = [[r for r in valid if r[0] in d] for d in domains]
            ordered = [r for d in clustered for r in d] or valid
            if len(ordered) != len(valid):
                raise ValueError("incomplete cache topology")
            yield name, sum(ordered[:n], ())
            if (
                n in (4, 6)
                and len(clustered) >= 2
                and min(map(len, clustered[:2])) >= n // 2
            ):
                yield (
                    name + "-split",
                    sum(clustered[0][: n // 2] + clustered[1][: n // 2], ()),
                )


def masks(root, allowed):
    rows = groups(root, allowed)
    try:
        domains = groups(root, allowed, "cache/index3/shared_cpu_list")
        if any(
            (root / f"cpu{c}/cache/index3/level").read_text().strip() != "3"
            for c in allowed
        ):
            domains = ()
    except OSError:
        domains = ()
    for name, cpus in profiles(rows, domains):
        print(name, ",".join(map(str, cpus)))


def verify(pid, selected):
    checked = 0
    for status in Path(f"/proc/{pid}/task").glob("*/status"):
        try:
            lines = status.read_text().splitlines()
        except FileNotFoundError:
            continue
        spec = next(l.split()[-1] for l in lines if l.startswith("Cpus_allowed_list:"))
        if not expand(spec) <= set(selected):
            raise ValueError("thread outside chosen CPUs")
        checked += 1
    if not checked:
        raise ValueError("no live threads")
    return checked


if __name__ == "__main__":
    masks(ROOT, os.sched_getaffinity(0))
