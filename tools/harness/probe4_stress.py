"""Non-timing controls, independent of the two measured blocks."""

import json
import sys
from pathlib import Path

from probe4_check import check
from probe4_worker import ORDER, Worker, require


def stress(build):
    worker = Worker(build / "probe4", 131072, 2, True)
    try:
        print(json.dumps(worker.info), flush=True)
        refs = {}
        for case in range(12):
            for i in range(2):
                r = worker.group("reference", case, ORDER[i])
                require(
                    refs.setdefault(case, r["scores"]) == r["scores"], "reference drift"
                )
                print(
                    json.dumps(
                        {
                            "case": case,
                            "ref": i,
                            "scores": r["scores"],
                            "follow": worker.follow(),
                        }
                    ),
                    flush=True,
                )
        for delay in (0, 20, 100, 250, 500, 2000):
            tool, r = check(
                build / "crimson",
                delay,
                lambda: worker.group("shared", 0, "RFPS"),
                worker.cancel,
            )
            print(
                json.dumps(
                    {
                        "tool": tool,
                        "aborted": r.get("aborted", False),
                        "release_ns": r["release_ns"],
                        "follow": worker.follow(),
                    }
                ),
                flush=True,
            )
        for i in range(600):
            case = i % 12
            order = ORDER[(i + i // 24) % 24]
            abort = (i % 5 or None) if i >= 100 else None
            r = worker.group("shared", case, order, abort)
            require(bool(abort) == r.get("aborted", False), "abort mismatch")
            if not abort:
                require(r["scores"] == refs[case], "score mismatch")
            rss = next(
                x
                for x in Path(f"/proc/{worker.p.pid}/status").read_text().splitlines()
                if x.startswith("VmRSS")
            )
            print(
                json.dumps(
                    {
                        "iteration": i,
                        "case": case,
                        "order": order,
                        "abort": abort,
                        "elapsed_ns": r.get("elapsed_ns"),
                        "rss_kib": int(rss.split()[1]),
                        "follow": worker.follow(),
                    }
                ),
                flush=True,
            )
    finally:
        worker.close()


if __name__ == "__main__":
    stress(Path(sys.argv[1]))
