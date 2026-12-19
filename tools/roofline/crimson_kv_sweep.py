#!/usr/bin/env python3
"""Model and verify a single active K/V history for Crimson cold prefill.

The planner uses real Q8 sizes. The optional CPU test stores one unique uint64
tag per K and V cell. It exercises placement and copying, not neural arithmetic.
Python 3.10+; --verify requires NumPy. No network, weights or GPU needed.
"""
import argparse
import csv
from dataclasses import astuple, dataclass, fields
from pathlib import Path

LAYERS = 10
PAGE = 2048
Q8_CELL = 2 * 2 * 272  # K and V, two KV heads
PAGE_BYTES = PAGE * Q8_CELL
MIB = 1 << 20


@dataclass(frozen=True)
class Window:
    start: int
    end: int
    pinned_pages_per_layer: int
    used_pages: int
    history_h2d_bytes: int
    append_d2h_bytes: int

    @property
    def pinned(self):
        return self.pinned_pages_per_layer * PAGE


def plan(tokens, batch, pages, pin):
    """Interleave persistent head pages, put one shared suffix after them."""
    windows = []
    previous_pin = 0
    for start in range(0, tokens, batch):
        end = min(start + batch, tokens)
        depth = (end + PAGE - 1) // PAGE
        if depth > pages:
            raise ValueError(f"{depth} pages needed for one layer, only {pages} available")
        # L*h permanent pages + (depth-h) shared pages.
        keep = min(depth, (pages - depth) // (LAYERS - 1)) if pin else 0
        old_kept = min(start, keep * PAGE)
        if old_kept > previous_pin:
            raise RuntimeError("an absent prefix page would be treated as resident")
        windows.append(Window(start, end, keep, depth + (LAYERS - 1) * keep,
                              (start - old_kept) * LAYERS * Q8_CELL,
                              (end - start) * LAYERS * Q8_CELL))
        previous_pin = keep * PAGE
    return windows


def physical(position, layer, pinned):
    """Cell index in one of two separate, equally sized planes."""
    if position < pinned:
        page, offset = divmod(position, PAGE)
        return (page * LAYERS + layer) * PAGE + offset
    return position + (LAYERS - 1) * pinned


def verify(windows, pages, ring):
    """Simulate all transfers and check every prefix cell, including both planes."""
    import numpy as np

    n = windows[-1].end
    # Independent reference, logical layout [layer, token, K/V].
    reference = np.arange(1, LAYERS * n * 2 + 1, dtype=np.uint64).reshape(LAYERS, n, 2)
    host = np.zeros_like(reference)
    pool = np.zeros((pages * PAGE, 2), dtype=np.uint64)
    checked = 0
    for window in windows:
        p, e, h = window.start, window.end, window.pinned
        shared = LAYERS * h
        copied_in = copied_out = 0
        for layer in range(LAYERS):
            # Poison the suffix to catch accidental reuse of a different layer.
            if e > h:
                pool[shared:shared + e - h].fill(0)
            if p > h:
                pool[shared:shared + p - h] = host[layer, h:p]
                copied_in += p - h
            # Each physical chunk appends only its real positions.
            for first in range(p, e, PAGE):
                last = min(first + PAGE, e)
                addr = physical(first, layer, h)
                dst = pool[addr:addr + last - first]
                dst[:] = reference[layer, first:last]
                host[layer, first:last] = dst
                copied_out += last - first
                # Check all visible positions at the chunk boundary. In-kernel
                # causal masking and the original selection are separate GPU gates.
                for page_start in range(0, min(h, last), PAGE):
                    count = min(PAGE, last - page_start)
                    offset = physical(page_start, layer, h)
                    if not np.array_equal(pool[offset:offset + count],
                                          reference[layer, page_start:page_start + count]):
                        raise RuntimeError(f"pin mismatch at {layer=}, {last=}, {page_start=}")
                if last > h and not np.array_equal(pool[shared:shared + last - h],
                                                  reference[layer, h:last]):
                    raise RuntimeError(f"shared K/V mismatch at {layer=}, {last=}")
                checked += 1
        if (copied_in * Q8_CELL != window.history_h2d_bytes or
                copied_out * Q8_CELL != window.append_d2h_bytes or window.used_pages > pages):
            raise RuntimeError("transfer ledger or arena bound mismatch")
    if not np.array_equal(host, reference):
        raise RuntimeError("incomplete host mirror")
    # Simulate the handoff after releasing the scratch loan. Each layer now
    # owns its ordinary decode ring, with nonzero offsets and wrap-around.
    recent = np.arange(max(0, n - ring), n)
    for layer in range(LAYERS):
        restored = np.zeros((ring, 2), dtype=np.uint64)
        restored[recent % ring] = host[layer, recent]
        if not np.array_equal(restored[recent % ring], reference[layer, recent]):
            raise RuntimeError("decode handoff mismatch")
    return checked


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tokens", type=int, default=499_999, help="prefill positions only")
    parser.add_argument("--batch", type=int, default=8192, help="multiple of 2048")
    parser.add_argument("--ring", type=int, default=90112, help="trunk ring cells per layer")
    parser.add_argument("--slots", type=int, default=0, help="reclaimable decode slots per layer")
    parser.add_argument("--reserve-mib", type=float, default=340,
                        help="additional batch cost charged against the loan, in MiB")
    parser.add_argument("--verify", action="store_true", help="check the two schedules on CPU")
    parser.add_argument("--csv", type=Path, help="optional pinned-schedule transfer ledger")
    args = parser.parse_args()
    if min(args.tokens, args.batch, args.ring) < 1 or args.batch % PAGE:
        parser.error("positive tokens, ring and batch needed; batch must be a multiple of 2048")
    if args.slots < 0 or not 0 <= args.reserve_mib < float("inf"):
        parser.error("slots and reserve must be nonnegative and finite")
    loan = LAYERS * (args.ring + 4 * args.slots) * Q8_CELL
    pages = int((loan - args.reserve_mib * MIB) // PAGE_BYTES)
    need = (args.tokens + PAGE - 1) // PAGE
    if pages < need:
        parser.error(f"single-layer layout infeasible: need {need} pages, have {pages}")
    print(f"Q8 model: {args.tokens:,} positions, batch {args.batch:,}, {LAYERS} layers")
    print(f"Loan {loan/MIB:.3f} MiB, reserve {args.reserve_mib:.3f} MiB, {pages} usable pages")
    handoff = min(args.tokens, args.ring) * LAYERS * Q8_CELL
    for pin in (False, True):
        windows = plan(args.tokens, args.batch, pages, pin)
        read = sum(w.history_h2d_bytes for w in windows)
        append = sum(w.append_d2h_bytes for w in windows)
        print(f"{'pinned' if pin else 'plain'}: {len(windows)} windows, "
              f"peak {max(w.used_pages for w in windows)} pages, "
              f"final pinned cells/layer {windows[-1].pinned:,}")
        print(f"  history H2D {read/1e9:.6f} GB, append D2H {append/1e9:.6f} GB, "
              f"handoff H2D {handoff/1e9:.6f} GB, total {(read+append+handoff)/1e9:.6f} GB")
        if args.verify:
            print(f"  CPU placement OK: {verify(windows, pages, args.ring):,} layer-chunks")
        if pin and args.csv:
            with args.csv.open("x", encoding="utf-8", newline="") as output:
                writer = csv.writer(output)
                writer.writerow(field.name for field in fields(Window))
                writer.writerows(astuple(w) for w in windows)


if __name__ == "__main__":
    main()
