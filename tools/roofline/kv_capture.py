#!/usr/bin/env python3
"""Measure one 500k sweep arm on a fresh preloaded loopback server."""

import argparse
import http.client
import json
import random
import re
import socket
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import context_probe as probe

RF = "186cf0eca6fc8d5ec01caed175bfcc3db56bf5b23ab767d517af34a3f05f925f"


def history(n, extra):
    """A synthetic code review history with changing files, diffs and tests."""
    rng = random.Random(9711)
    lines = ["Review the following development transcript.\n"]
    for i in range(n):
        mod = rng.choice(("parser", "worker", "reader", "index", "writer", "buffer"))
        start, step = rng.randrange(1, 2000), rng.randrange(2, 128)
        name = f"{mod}_{i}"
        lines.append(
            f"Developer: Fix the boundary in src/{mod}/part_{i}.rs.\n"
            f"Reviewer: Include the last complete block at offset {start}.\n"
            f"@@ fn {name}(len: usize) -> usize {{\n"
            f"-    (len - {start}) / {step}\n"
            f"+    len.saturating_sub({start}) / {step}\n"
            " }\n"
            f"#[test] fn check_{name}() {{\n"
            f"    assert_eq!({name}({start - 1}), 0);\n"
            f"    assert_eq!({name}({start + step}), 1);\n"
            "}\n"
            f"CI: cargo test check_{name} ... ok\n"
        )
    lines.append("CI checksum: 0" + "1" * extra + "\n")
    lines.append(
        "Return only the final corrected Rust function including its signature and body."
    )
    return "".join(lines)


def prepare(api, args):
    if args.workload == "rf":
        shape = (20169, 62) if args.tokens == 500000 else probe.fit(api, args)
        body, ids, gold, fields = probe.prepare(api, args, shape)
        if args.tokens == 500000 and fields["ids"] != RF:
            raise ValueError("RF500 fingerprint changed")
        return body, fields, gold
    n = 3000
    for _ in range(10):
        body = probe.request(args, history(n, 0), True)
        _, ids, _ = api.encode(body)
        delta = args.tokens - len(ids)
        if 0 <= delta < 256:
            body = probe.request(args, history(n, delta), True)
            rendered, ids, _ = api.encode(body)
            if (
                len(ids) != args.tokens
                or body["messages"][0]["content"].encode() not in rendered
            ):
                raise ValueError("coding prompt truncated or length changed")
            return body, probe.fingerprint(body, rendered, ids), None
        n += round((delta - 128) * n / len(ids))
    raise ValueError("cannot fit coding history")


def metrics(port):
    con = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        con.request("GET", "/metrics")
        lines = con.getresponse().read().decode().splitlines()
        return {
            k.removeprefix("amd_engine_"): float(v)
            for k, v in (s.split() for s in lines if s.startswith("amd_engine_"))
        }
    finally:
        con.close()


def cancel(api, body, delay=2.5, *, tokens=500000):
    before = metrics(api.port)
    con = http.client.HTTPConnection("127.0.0.1", api.port, timeout=15)
    try:
        data = probe.canonical({**body, "cache_prompt": False})
        con.request(
            "POST", "/v1/chat/completions", data, {"Content-Type": "application/json"}
        )
        response = con.getresponse()
        if (
            response.status != 200
            or int(response.getheader("x-prompt-tokens")) != tokens
        ):
            raise ValueError("unexpected cancellation prompt")
        time.sleep(delay)
        if metrics(api.port)["requests_pending"] != 1:
            raise ValueError("no prefill to cancel")
        cut = time.monotonic()
        con.sock.shutdown(socket.SHUT_RDWR)
        response.close()
    finally:
        con.close()
    while time.monotonic() - cut < 12:
        after = metrics(api.port)
        if (
            after["requests_pending"] == 0
            and after["requests_disconnected_total"]
            == before["requests_disconnected_total"] + 1
        ):
            elapsed = (time.monotonic() - cut) * 1000
            partial = after["prompt_tokens_total"] - before["prompt_tokens_total"]
            if not (
                0 < partial < tokens
                and after["tokens_predicted_total"] == before["tokens_predicted_total"]
                and after["prompt_tokens_cached_total"]
                == before["prompt_tokens_cached_total"]
            ):
                raise ValueError("invalid cancellation")
            return {
                "cancel_ms": elapsed,
                "partial": int(partial),
                "cut_ns": round(cut * 1e9),
            }
        time.sleep(0.01)
    raise RuntimeError("slot was not released")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--workload", choices=["rf", "code"], required=True)
    parser.add_argument(
        "--arm",
        choices=[
            "single",
            "x",
            "plain",
            "pinned",
            "legacy",
            "pinned280",
            "pinned440",
            "disabled",
            "normal",
        ],
        required=True,
    )
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--host-layers", type=int, default=0)
    parser.add_argument(
        "--positions",
        type=int,
        choices=[4096, 32768, 98591, 127998, 499999],
        default=499999,
    )
    parser.add_argument("--cancel-delay", type=float, default=2.5)
    parser.add_argument("--warm-turn", action="store_true")
    args = parser.parse_args()
    args.tokens, args.max_tokens, args.seed, args.warm, args.edit = (
        args.positions + 1,
        128 if args.positions == 499999 else 8,
        1,
        True,
        False,
    )
    api = probe.Local(args.port)
    model = api.send("/v1/models")["data"][0]
    args.model = model["id"]
    engine = model["meta"]["engine"]
    slot = api.send("/slots")[0]
    if slot["is_processing"] or slot["id_task"] != 0:
        raise ValueError("use a fresh server")
    if not (
        engine["ctx"] == engine["seq_ctx"] == 524288
        and engine["seqs"] == 1
        and engine["kv"] == "q8_0"
        and engine["kv_hot"] == 90112
        and engine["spec_depth"] == 2
        and (engine["host_expert_layers"] or 0) == args.host_layers
        and engine["prefill_chunk_tokens"] == 2048
        and engine["prefill_batch_tokens"] == (2048 if args.arm == "single" else 8192)
    ):
        raise ValueError("unexpected execution plan")

    def server():
        return args.out.with_name("server.log").read_text()

    pages = {"pinned280": 280, "pinned440": 440}.get(args.arm)
    if pages:
        pattern = rf"sweep layout requested_pages={pages} effective_pages=(\d+) pool_bytes=(\d+) .* ring=90112 copy=serial "
        match = re.search(pattern, server())
        if not match or int(match[1]) != pages or int(match[2]) != pages * 2228224:
            raise ValueError("unexpected page plan before POST")
        pages = int(match[1])
    body, fields, gold = prepare(api, args)
    print("prepared", fields["ids"], flush=True)
    warm = probe.request(args, (ROOT / "bench/workloads/novel.txt").read_text(), False)
    probe.chat(api, {**warm, "max_tokens": 64})
    abort = cancel(api, body, args.cancel_delay) if args.tokens == 500000 else {}
    print("cancel", abort, flush=True)
    if api.send("/slots")[0]["is_processing"]:
        raise ValueError("worker still busy")
    start = time.time_ns()
    result = probe.chat(api, body, nanoseconds=True)
    end = time.time_ns()
    probe.check_counts(result, args.tokens, False, 0)
    if (
        result["timings"]["prefix_n"]
        or result["timings"]["resume"] != "reset"
        or not result["visible_ttft_ns"]
        or not result["answer"]
        or result["stop"] not in ("stop", "length")
    ):
        raise ValueError("prefix reuse or incomplete answer")
    grade = (
        probe.grade(result["answer"], result["stop"], gold, probe.records(1)[1])
        if gold
        else {}
    )
    transitions = (
        re.findall(r"sweep handoff positions=(\d+) ns=(\d+)", server()) if pages else []
    )
    if pages and args.positions > 90112:
        if not transitions or int(transitions[-1][0]) != args.positions:
            raise ValueError("sweep did not finish")
        if (
            f"sweep begin pinned=true pages={pages} hot=90112 total={args.positions}"
            not in server()
        ):
            raise ValueError("sweep path not taken")
    row = dict(
        effective_pages=pages,
        host_layers=args.host_layers,
        handoff_ns=int(transitions[-1][1]) if transitions else None,
        prefill_positions=args.positions,
        workload=args.workload,
        arm=args.arm,
        start=start,
        end=end,
        answer_sha256=probe.sha(result["answer"].encode()),
        **abort,
        **fields,
        **result,
        **grade,
    )
    with args.out.open("x") as f:
        print(json.dumps(row, allow_nan=False), file=f)
    if args.warm_turn:
        follow = {
            **body,
            "messages": body["messages"]
            + [
                {"role": "assistant", "content": result["answer"]},
                {"role": "user", "content": "Repeat the same answer."},
            ],
        }
        warm_result = probe.chat(api, follow, nanoseconds=True)
        if not warm_result["timings"]["cache_n"]:
            raise ValueError("warm probe had no reuse")
        args.out.with_name("warm.json").write_text(json.dumps(warm_result))
    print("complete", result["visible_ttft_ms"], row["answer_sha256"], grade)


if __name__ == "__main__":
    main()
