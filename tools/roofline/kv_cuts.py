#!/usr/bin/env python3
"""Check completed replay disconnects and export the server/client time split."""

import argparse
import csv
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kv_disconnect import events
from kv_ledger import ledger


def cuts(paths):
    fingerprint = None
    seen = set()
    for path in sorted(paths):
        server = (path / "server.log").read_text()
        trace = events(server)
        if (
            not (path / "run.log").read_text().rstrip().endswith("status=0")
            or "released all tracked buffers" not in server
            or (path / "watchdog-stop.log").exists()
            or (path / "kernel.log").read_text().strip()
        ):
            raise ValueError(f"{path} unsafe run")
        pages = int(path.name.split("-")[-1].removeprefix("pinned"))
        if pages not in (280, 440) or f"effective_pages={pages} " not in server:
            raise ValueError("unknown page layout")
        for line in (path / "disconnect.jsonl").read_text().splitlines():
            r = json.loads(line)
            start, end = r["start"], r["end"]
            key = pages, r["event"], start
            if key in seen:
                raise ValueError("duplicate cut")
            seen.add(key)
            signature = r["ids_sha"], r["tokens_sha"], r["answer_sha"]
            if fingerprint is None:
                fingerprint = signature
            if fingerprint != signature:
                raise ValueError("recovery fingerprints changed")
            mark, cut, close, complete, idle = (
                r[k] for k in ("marker_s", "cut_s", "closed_s", "completed_s", "idle_s")
            )
            if not mark <= cut <= close < complete <= idle:
                raise ValueError("missed cancellation window")
            pin = r["pinned"]
            window = ledger(pages, 499999 if end > 98591 else 98591)[start // 8192]
            if (start, end, pin) != (
                window["start"],
                window["end"],
                window["private_pages_per_layer"] * 2048,
            ):
                raise ValueError("non-batch cancellation")
            for label, t in [(r["event"], mark), ("complete", complete)]:
                if (label, start, end, pin, t) not in trace:
                    raise ValueError("unmatched client event")
            transitions = [
                t
                for k, p, e, h, t in trace
                if k == "handoff"
                and (p, e, h) == (start, end, pin)
                and mark <= t < complete
            ]
            if len(transitions) != 1:
                raise ValueError("missing or duplicate handoff")
            handoff = max(cut, transitions[0])
            warm = None
            if end > 98591:
                warm = json.loads((path / "warm.json").read_text())
                if not warm["timings"]["cache_n"]:
                    raise ValueError("missing warm reuse")
            yield {
                "pages": pages,
                "event": r["event"],
                "start": start,
                "end": end,
                "pinned": pin,
                "disconnect_monotonic_s": cut,
                "batch_remaining_ms": 1000 * (handoff - cut),
                "handoff_remaining_ms": 1000 * (complete - handoff),
                "idle_poll_ms": 1000 * (idle - complete),
                "until_idle_ms": 1000 * (idle - cut),
                "warm_cached": warm["timings"]["cache_n"] if warm else None,
                "warm_visible_ms": warm["visible_ttft_ns"] / 1e6 if warm else None,
                "recovery_tokens_sha": r["tokens_sha"],
            }
    required = set()
    for pages, shrink in ((280, 57344), (440, 90112)):
        for phase, p in (
            ("batch", shrink - 8192),
            ("batch", shrink),
            ("record_mirror", 90112),
            ("record_mirror", 491520),
            ("handoff", 98304),
        ):
            required.add((pages, phase, p))
    if seen != required:
        raise ValueError("incomplete disconnect suite")


if __name__ == "__main__":
    arg = argparse.ArgumentParser(description=__doc__)
    arg.add_argument("runs", type=Path, nargs="+")
    rows = list(cuts(arg.parse_args().runs))
    writer = csv.DictWriter(sys.stdout, fieldnames=rows[0], lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
