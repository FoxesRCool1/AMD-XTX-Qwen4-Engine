#!/usr/bin/env python3
"""Synthetic AMD-Engine cache replay. Use from repo root with a fresh dedicated server.
No GPU/network on --self-test. JSONL on stdout. No prompts or answers in our rows.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import sys
import time


def emit(**obj):
    print(json.dumps(obj, sort_keys=True, ensure_ascii=False), flush=True)


def prompts(mode, parent, child):
    # Repeated words follow tools/multiagent/edges.py. Actual counts come from the server.
    root = " red" * parent
    result = {"P": root}
    for key, word in zip("ABC", (" blue", " green", " white"), strict=True):
        lead = {"compact": "", "shared": root, "independent": word * parent}[mode]
        result[key] = lead + word * child
    return result


def events_summary(t):
    events = t["cache_events"]
    return dict(
        handover_evictions=sum(e.get("kind") == "evict" and e.get("reason") == "handover"
                               for e in events),
        consumed_branches=sum(e.get("kind") == "restore" and e.get("branch") is True
                              and e.get("retained") is False for e in events),
        refused=int(bool(t["park_refused"])),
    )


def run(c, args, log=emit):
    m = c.meta
    ps = prompts(args.mode, args.parent, args.child)
    if args.width > m["seqs"]:
        raise ValueError("width exceeds resident seats")
    if max(len(p.split()) for p in ps.values()) + 256 + args.output > m["seq_ctx"]:
        raise ValueError("scenario exceeds estimated per-seat allowance")
    keys = ("seqs", "seq_ctx", "kv_hot", "park", "park_budget_bytes",
            "host_cache_budget_bytes", "resident_host_kv_bytes", "prefill_chunk_tokens")
    log(kind="config", params=vars(args), engine={k: m.get(k) for k in keys})
    controls = {}
    counts = dict(handover_evictions=0, consumed_branches=0, refused=0)
    mismatch, full, extra, peak = [], 0, 0, 0
    first = time.monotonic()
    work_start = None

    def request(label):
        start = time.monotonic()
        t, answer = c.chat(ps[label], args.output)
        return label, t, answer, start - first, time.monotonic() - first

    with ThreadPoolExecutor(max_workers=args.width) as pool:
        for i, wave in enumerate(("P", "AB", "C", "P", "CB", "A", "P")):
            if i == 1:
                work_start = time.monotonic()
            rows = sorted(pool.map(request, wave), key=lambda r: r[4])
            for label, t, ans, begin, end in rows:
                total = t["cache_n"] + t["prompt_n"]
                if total <= 0 or t["predicted_n"] <= 0:
                    raise RuntimeError("empty prompt or response")
                if i and t.get("load_ms", 0):
                    raise RuntimeError("server reloaded during trace")
                same = None
                if label in controls:
                    same = controls[label] == (total, ans)
                    if not same:
                        mismatch.append([i, label])
                else:
                    controls[label] = (total, ans)
                if i and label == "P":
                    full += int(t["cache_n"] == 0)
                    extra += max(0, t["prompt_n"] - 1)
                for k, v in events_summary(t).items():
                    counts[k] += v
                peak = max(peak, t["cache_memory"]["peak_bytes"])
                log(kind="request", wave=i, agent=label, start_s=begin, end_s=end,
                    rendered_n=total, equal_repeat=same,
                    input_sha256=hashlib.sha256(ps[label].encode()).hexdigest(),
                    timings=t)
    elapsed = time.monotonic() - work_start
    drained = c.drained()
    ok = not mismatch and (not args.strict_parent or extra == 0)
    log(kind="summary", elapsed_after_prime_s=elapsed, cold_inclusive_s=end,
        parent_complete_misses=full, parent_extra_read=extra, host_cache_peak_bytes=peak,
        mismatches=mismatch, drained=drained, passed=ok, **counts)
    return 0 if ok else 1


def self_test(args):
    class Mock:
        meta = {"seqs": 2, "seq_ctx": 262144}
        def __init__(self, fault):
            self.fault = fault
            self.parent_calls = 0

        def chat(self, text, n):
            size = len(text.split()) + 22
            p = text == " red" * args.parent
            if p:
                self.parent_calls += 1
            warm = p and self.parent_calls > 1
            read = 1 if warm and self.fault != "miss" else size
            events = [{"kind": "restore", "branch": True, "retained": False},
                      {"kind": "evict", "reason": "handover"}] if warm else []
            t = dict(prompt_n=read, cache_n=size-read, predicted_n=n,
                     cache_events=events, park_refused=False, cache_memory={"peak_bytes": 1000})
            return t, (text[:11], self.fault == "drift" and warm)

        def drained(self):
            return {"pending": 0}
    args.parent, args.child, args.strict_parent = 100, 25, True
    for args.mode in ("compact", "shared", "independent"):
        for args.width in (1, 2):
            for fault in ("none", "miss", "drift"):
                records = []
                rc = run(Mock(fault), args, lambda **r: records.append(r))
                res = records[-1]
                if (rc != int(fault != "none") or len(records) != 11
                        or res["consumed_branches"] != 2 or res["handover_evictions"] != 2
                        or res["parent_extra_read"] != (242 if fault == "miss" else 0)
                        or len(res["mismatches"]) != (2 if fault == "drift" else 0)):
                    raise RuntimeError(res)
    emit(mock_scenarios=18, passed=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--live", action="store_true", help="send to a fresh local test server")
    parser.add_argument("--port", type=int, default=8090)
    parser.add_argument("--mode", choices=["compact", "shared", "independent"], default="compact")
    parser.add_argument("--width", type=int, choices=[1, 2], default=2)
    parser.add_argument("--parent", type=int, default=100000, help="filler words, not exact tokens")
    parser.add_argument("--child", type=int, default=10000, help="additional filler words")
    parser.add_argument("--output", type=int, default=4, choices=[4, 16, 64, 384])
    parser.add_argument("--strict-parent", action="store_true", help="fail if exact P retries read >1 token")
    args = parser.parse_args()
    if args.self_test:
        return self_test(args)
    if not args.live or not (1 <= args.port <= 65535 and 1 <= args.parent <= 262144
                             and 1 <= args.child <= 262144):
        parser.error("use --self-test or --live with valid lengths and port")
    repo_client = Path.cwd() / "tools" / "multiagent" / "client.py"
    if not repo_client.is_file():
        parser.error("run from AMD-Engine root, verify tools/multiagent/client.py")
    sys.path.insert(0, str(repo_client.parent))
    from client import Client
    return run(Client(args.port), args)


if __name__ == "__main__":
    sys.exit(main())
