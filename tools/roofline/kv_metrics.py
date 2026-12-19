"""Checked measurements for the serial cold sweep. Times are ns unless noted."""

from math import isfinite

from kv_ledger import POSITIONS
from work import elapsed_ticks


def query_ns(first, last, bits, period_ns, bound_ns, *, available):
    """Use a fence-bounded host duration to rule out ambiguous wraps."""
    if not available or first is None or last is None:
        return None
    if (
        type(bits) is not int
        or not 1 <= bits <= 64
        or type(first) is not int
        or type(last) is not int
        or not 0 <= first < 1 << 64
        or not 0 <= last < 1 << 64
        or not isfinite(period_ns)
        or period_ns <= 0
        or not isfinite(bound_ns)
    ):
        raise ValueError("invalid timestamp metadata")
    duration = elapsed_ticks(first, last, bits) * period_ns
    if duration > bound_ns or duration + (1 << bits) * period_ns <= bound_ns:
        raise ValueError("inconsistent fence interval or ambiguous wrap")
    return duration


def coverage(events, expected_ids, capacity, clock):
    """Union of half-open spans on one time axis, one query pair per event."""
    if not clock or not expected_ids or len(set(expected_ids)) != len(expected_ids):
        raise ValueError("invalid clock or event plan")
    if type(capacity) is not int or capacity < 2 * len(expected_ids):
        raise ValueError("insufficient query pool")
    spans = []
    seen = set()
    for key, source, start, end in events:
        if key in seen or source != clock:
            raise ValueError("duplicate event or incompatible clock")
        seen.add(key)
        if (
            start is None
            or end is None
            or not isfinite(start)
            or not isfinite(end)
            or not 0 <= start <= end
        ):
            raise ValueError("missing or inverted span")
        spans.append((start, end))
    if seen != set(expected_ids):
        raise ValueError("incomplete or unexpected event set")
    total = right = 0
    for start, end in sorted(spans):
        total += max(0, end - max(right, start))
        right = max(right, end)
    return total


def target(ttft_ns, prefill_ns, exclusive_ns=None):
    """Strict lower bounds for one nested run. None means no finite solution."""
    if not 0 < prefill_ns <= ttft_ns or not isfinite(ttft_ns):
        raise ValueError("non-nested prefill")
    gap = max(0, ttft_ns - 60_000_000_000)
    budget = prefill_ns + 60_000_000_000 - ttft_ns
    result = {
        "gap_ns": gap,
        "rate_gt": POSITIONS * 1e9 / budget if budget > 0 else None,
    }
    if exclusive_ns is not None:
        if not 0 <= exclusive_ns <= ttft_ns:
            raise ValueError("invalid exclusive time")
        result["speedup_gt"] = (
            exclusive_ns / (exclusive_ns - gap) if exclusive_ns > gap else None
        )
    return result
