"""Read process counters and summarize Crimson SSE without retaining reply text."""

import argparse
import hashlib
import json
import math
import os
import time
from pathlib import Path
from statistics import median


def read(path):
    try:
        return Path(path).read_text().strip()
    except OSError:
        return None


def stat(text):
    if not text:
        return None
    cols = text.rsplit(")", 1)[1].split()
    return {
        "start": int(cols[19]),
        "ticks": int(cols[11]) + int(cols[12]),
        "minor": int(cols[7]),
        "major": int(cols[9]),
    }


def sample(pid):
    root = Path("/proc") / str(pid)
    p = stat(read(root / "stat"))
    if p is None:
        raise RuntimeError("process unavailable")
    p["pid"] = pid
    p["time"] = time.monotonic_ns()
    for task in (root / "task").iterdir():
        if read(task / "comm") == "engine":
            # Loader helpers inherit the engine name. The owner exists before loading.
            candidate = stat(read(task / "stat"))
            if candidate and (
                "engine" not in p or candidate["start"] < p["engine"]["start"]
            ):
                p["engine"] = candidate
    for name in ("status", "smaps_rollup"):
        for line in (read(root / name) or "").splitlines():
            key, _, val = line.partition(":")
            if key in ("VmRSS", "VmHWM", "VmLck", "RssAnon", "Threads", "Pss", "Swap"):
                p[key] = int(val.split()[0])
    return p


def delta(a, b, tokens, hz=None):
    hz = hz or os.sysconf("SC_CLK_TCK")
    if not a or not b or a["pid"] != b["pid"] or a["start"] != b["start"]:
        raise ValueError("missing process or restart")
    wall = (b["time"] - a["time"]) / 1e9
    if wall <= 0 or any(b[k] < a[k] for k in ("ticks", "minor", "major")):
        raise ValueError("clock or counter regression")
    cpu = (b["ticks"] - a["ticks"]) / hz
    x, y = a.get("engine"), b.get("engine")
    eng = None
    if x and y and x["start"] == y["start"] and y["ticks"] >= x["ticks"]:
        eng = (y["ticks"] - x["ticks"]) / hz
    return dict(
        cpu_s=cpu,
        engine_s=eng,
        wall_s=wall,
        cores=cpu / wall,
        cpu_per_1k=1000 * cpu / tokens if tokens else None,
        minor=b["minor"] - a["minor"],
        major=b["major"] - a["major"],
        **{
            k: b.get(k)
            for k in ("VmRSS", "VmHWM", "RssAnon", "VmLck", "Pss", "Swap", "Threads")
        },
    )


def summary(rows, key):
    vals = sorted(
        r[key] for r in rows if r["status"] == "ok" and r.get(key) is not None
    )
    n = len(vals)
    return {
        "total": len(rows),
        "errors": sum(r["status"] != "ok" for r in rows),
        "n": n,
        "p50": median(vals) if n else None,
        "p95": vals[math.ceil(0.95 * n) - 1] if n else None,
        "p99": vals[math.ceil(0.99 * n) - 1] if n else None,
        "exploratory95": n < 200,
        "exploratory99": n < 1000,
    }


def parse_sse(lines, start, clock=time.monotonic_ns):
    """Consume one chat completion, timed from request start in monotonic ns."""
    row = {
        "first_event_ms": None,
        "ttft_content_ms": None,
        "first_tool_ms": None,
        "first_reasoning_ms": None,
        "status": "truncated",
    }
    parts = {"content": [], "reasoning_content": []}
    calls = {}
    t = {}
    for line in lines:
        if not line.startswith(b"data:"):
            continue
        ms = (clock() - start) / 1e6
        data = line[5:].strip()
        if data == b"[DONE]":
            if row.get("finish") and "predicted_n" in t:
                row["status"] = "ok"
            break
        event = json.loads(data)
        if "error" in event:
            row["status"] = "server-error"
            break
        if row["first_event_ms"] is None:
            row["first_event_ms"] = ms
        t = event.get("timings", t)
        for choice in event["choices"]:
            d = choice["delta"]
            if choice.get("finish_reason"):
                row["finish"] = choice["finish_reason"]
            for field, stamp in (
                ("content", "ttft_content_ms"),
                ("reasoning_content", "first_reasoning_ms"),
            ):
                if d.get(field):
                    parts[field].append(d[field])
                    if row[stamp] is None:
                        row[stamp] = ms
            for call in d.get("tool_calls", []):
                if row["first_tool_ms"] is None:
                    row["first_tool_ms"] = ms
                fn = calls.setdefault(call["index"], {"name": "", "arguments": ""})
                for k, v in call.get("function", {}).items():
                    fn[k] += v
    row["end_ms"] = (clock() - start) / 1e6
    payload = ["".join(v) for v in parts.values()] + [calls]
    row["text_hash"] = hashlib.sha256(json.dumps(payload).encode()).hexdigest()
    for k in (
        "queue_ms",
        "cache_n",
        "prompt_n",
        "prompt_ms",
        "ttft_ms",
        "load_ms",
        "draft_n",
        "draft_n_accepted",
        "rounds",
        "host_us",
        "predicted_ms",
    ):
        row[k] = t.get(k)
    row["output_tokens"] = t.get("predicted_n")
    row["decode_tps"] = t.get("predicted_per_second")
    return row


if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        description="Observe a running Linux process without sending requests."
    )
    parser.add_argument("pid", type=int)
    parser.add_argument("--seconds", type=float, default=10)
    args = parser.parse_args()
    if args.pid <= 0 or not math.isfinite(args.seconds) or args.seconds <= 0:
        parser.error("PID and window duration must be positive")
    before = sample(args.pid)
    time.sleep(args.seconds)
    print(json.dumps(delta(before, sample(args.pid), tokens=None), indent=2))
