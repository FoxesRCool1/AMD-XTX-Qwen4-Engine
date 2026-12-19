"""Read the actual serial sweep stream. Reject incomplete or duplicate coverage."""

import re
from collections import Counter, defaultdict
from math import isfinite

from kv_ledger import KINDS, ledger


def require(condition, message):
    if not condition:
        raise ValueError(message)


def put(mapping, key, record):
    require(key not in mapping, f"duplicate {key}")
    mapping[key] = record


def read_trace(server, n, pages, mode):
    # The unrelated warmup and the uncached cancellation have their own traces.
    line = f"sweep begin pinned=true pages={pages} hot=90112 total={n}"
    require(server.count(line) == (2 if n == 499999 else 1), "request count")
    content = server.rsplit(line, 1)[-1]
    require(content.count(f"sweep handoff positions={n} ") == 1, "missing handoff")
    windows, regions, host, submit, finish = {}, {}, {}, {}, {}
    phases = defaultdict(dict)
    ops = defaultdict(list)
    hist = {}
    clock = None
    last = None
    for line in content.splitlines():
        if line.startswith("kv_"):
            tag, *a = line.split()
            p = int(a[0])
            if tag == "kv_window":
                put(windows, p, tuple(map(int, a[1:])))
            elif tag == "kv_region":
                layer, kind, b, count = a[1:]
                require(
                    kind in KINDS[:2]
                    and 0 <= int(layer) < 10
                    and int(b) > 0
                    and int(count) > 0,
                    "invalid copy",
                )
                put(regions, (p, kind, int(layer)), (int(b), int(count)))
            elif tag == "kv_finish":
                require(p == n and int(a[3]) > 0, "invalid handoff")
                put(finish, a[1], (int(a[2]), int(a[3])))
            elif tag == "kv_submit":
                g, m, ns, q, queue, bits, period, rec, send, wait, stamp = a[1:]
                last = p, int(g)
                t = int(ns)
                meta = (int(queue), int(bits), float(period))
                clock = clock or meta
                require(
                    meta == clock
                    and 1 <= int(bits) <= 64
                    and 0 < float(period) < float("inf"),
                    "incompatible GPU clock",
                )
                times = tuple(map(float, (rec, send, wait, stamp)))
                require(
                    all(isfinite(v) and v >= 0 for v in times), "invalid CPU timings"
                )
                require(
                    0 < t < 2 ** int(bits) * float(period) and 2 <= int(q) <= 8192,
                    "query bounds",
                )
                require(
                    m == mode or (mode == "detail" and m == "depth"), "wrong trace mode"
                )
                put(submit, last, (t, int(q), m, times))
            elif tag == "kv_phase":
                g, name, ns, dispatch, barriers, ranges = a[1:]
                require(
                    (p, int(g)) == last
                    and int(ranges) > 0
                    and min(map(int, (ns, dispatch, barriers))) >= 0,
                    "orphan phase",
                )
                put(
                    phases[last],
                    name,
                    (int(ns), int(ranges), int(dispatch), int(barriers)),
                )
            else:
                raise ValueError(f"unrecognized trace event {tag}")
        elif line.startswith("pf_trace chunk "):
            fields = dict(re.findall(r"(\w+)=([^ ]+)", line))
            put(host, int(fields["pos"]), fields)
        elif line.startswith("pf_trace rf_moe "):
            row = dict(re.findall(r"(\w+)=([^ ]+)", line))
            key = int(row["pos"]), int(row["layer"])
            put(hist, key, row)
        elif line.startswith("pf_trace rf_op "):
            op = dict(re.findall(r"(\w+)=([^ ]+)", line))
            require(
                last and int(op["pos"]) == last[0] and int(op["i"]) == len(ops[last]),
                "detail index",
            )
            ops[last].append(op)
    plan = ledger(pages, n)
    require(
        set(finish) == {"index", "ring"}
        and finish["index"][0] == 9 * ((1315983360 - 980418560) // 10),
        "indexer move",
    )
    require(
        list(windows) == list(host) == [r["start"] for r in plan],
        "missing or unordered batch",
    )
    require(
        list(submit) == [(r["start"], g) for r in plan for g in range(r["chunks"])],
        "missing or unordered submission",
    )
    copies = []
    batches = []
    last_end = 0
    base = windows[0][3]
    for r in plan:
        p, e, h = r["start"], r["end"], r["private_pages_per_layer"]
        require(
            windows[p]
            == (e, h * 2048, pages, base, base + pages * 1114112, base + 980418560)
            and base > 0
            and base % 256 == 0,
            f"window {p}",
        )
        measured = {
            "start": p,
            "end": e,
            "h": h,
            "pages": pages,
            "ring_h2d": finish["ring"][0] if e == n else 0,
        }
        for kind in KINDS[:2]:
            layer = [regions.pop((p, kind, i), (0, 0)) for i in range(10)]
            require(
                len(set(layer)) == 1 and layer[0][1] % 2 == 0, f"layer copies at {p}"
            )
            pin = h * 2048
            if kind == "history_h2d":
                count = int(p > pin)
            else:
                count = (max(0, min(pin, e) - p) + 2047) // 2048 + int(e > pin)
            require(layer[0][1] == count * 2, "wrong command count")
            measured[kind] = sum(b for b, _ in layer)
            measured[kind + "_regions"] = count * 20
        copies.append(measured)
        chunk = host[p]
        start, end = float(chunk["t"]), float(chunk["end"])
        require(
            last_end <= start < end
            and int(chunk["n"]) == e - p
            and chunk["mtp"] == "1",
            "host interval",
        )
        last_end = end
        costs = Counter()
        dispatches = Counter()
        barriers = Counter()
        moe = {}
        detailed = submit[p, 0][2] == "detail"
        if detailed:
            for layer in range(40):
                row = hist.pop((p, layer), None)
                require(row is not None, "missing expert histogram")
                total, real = (
                    tuple(map(int, row[k].split(",")))
                    for k in ("counts", "real_counts")
                )
                routed = (e - p + 1) // 2 * 2
                require(
                    int(row["n"]) == e - p
                    and int(row["routed"]) == routed
                    and len(total) == len(real) == 256
                    and sum(total) == 8 * routed
                    and sum(real) == 8 * (e - p)
                    and all(
                        0 <= a <= b <= routed for a, b in zip(real, total, strict=True)
                    ),
                    "invalid expert count",
                )
                moe[layer] = (real, total)
        gpu = 0
        cpu = Counter()
        queries = 0
        for g in range(r["chunks"]):
            key = p, g
            ns, q, m, times = submit[key]
            require((m == "detail") == detailed, "partial detail")
            require(
                (times[1] + times[2]) * 1e9 < 2 ** clock[1] * clock[2], "ambiguous wrap"
            )
            queries += q
            gpu += ns
            cpu.update(
                dict(
                    zip(
                        ("record_s", "submit_s", "wait_s", "stamps_s"),
                        times,
                        strict=True,
                    )
                )
            )
            if m == "depth":
                require(
                    not phases[key] and q == 2 and not ops[key], "unexpected markers"
                )
                continue
            require(
                sum(v[0] for v in phases[key].values()) == ns
                and sum(v[1] for v in phases[key].values()) + 1 == q,
                "phase coverage",
            )
            costs.update({k: v[0] for k, v in phases[key].items()})
            dispatches.update({k: v[2] for k, v in phases[key].items()})
            barriers.update({k: v[3] for k, v in phases[key].items()})
            if m == "detail":
                require(
                    len(ops[key]) == q - 1
                    and sum(int(o["gpu_ns"]) for o in ops[key]) == ns,
                    "detail coverage",
                )
            else:
                require(not ops[key], "unexpected detail")
        batches.append(
            {
                "start": p,
                "end": e,
                "h": h,
                "host_s": end - start,
                "gpu_ns": gpu,
                "queries": queries,
                **cpu,
                "phase": costs,
                "dispatches": dispatches,
                "barriers": barriers,
                "hist": moe,
            }
        )
    require(set(phases).issubset(submit), "orphan phases")
    require(not hist, "unexpected expert histogram")
    require(not regions, "orphan copies")
    require(mode != "detail" or any(ops.values()), "missing detail sample")
    verified = ledger(pages, n, recorded=copies)
    require(
        not any(v for r in verified for k, v in r.items() if k.endswith("_difference")),
        "payload mismatch",
    )
    return batches, copies, finish, ops
