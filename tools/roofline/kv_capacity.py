"""One guarded XTX capacity step, including real disconnect and replay."""

import argparse
import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kv_capture import cancel, probe
from kv_continue import reject_overflow
from xtx_guard import require
from xtx_profile import DEPTHS


def verify_batches(log, tokens, pages):
    total = tokens - 1
    entries = [
        tuple(map(int, m))
        for m in re.findall(
            rf"^bounded batch start=(\d+) n=(\d+) total={total}$", log, re.MULTILINE
        )
    ]
    expected = [(i, min(8192, total - i)) for i in range(0, total, 8192)]
    require(entries == expected, f"batch sequence differs: {entries[-3:]}")
    limit = pages * 2048
    require(
        f"sweep handoff positions={min(total, limit)} ns=" in log,
        "missing fenced handoff",
    )
    marker = f"sweep tiered start={limit} total={total} pages={pages}"
    require(log.count(marker) == int(total > limit), "wrong transition")
    require(
        "sweep begin pinned=true" in log and "stage_slots=" in log,
        "missing sweep or stage",
    )
    return {
        "prefill": total,
        "full_batches": total // 8192,
        "rest": total % 8192,
        "sweep": min(total, limit),
    }


def boundary(api, base, first_ids, ctx, log):
    # Keep the existing million-token archive intact. Only grow a new turn.
    def make(n):
        request = {
            **base,
            "max_tokens": 1,
            "messages": base["messages"][:-1]
            + [{"role": "user", "content": "Checksum: " + "1" * n + "\nReply with X."}],
        }
        return request, api.send("/tokenize", request)["tokens"]

    _, ids = make(1)
    n = ctx - len(ids)
    request, ids = make(n)
    require(len(ids) == ctx - 1, "failed to render final usable input")
    for extra in (1, 2):
        bad, full = make(n + extra)
        require(len(full) == ctx - 1 + extra, "bad boundary fixture")
        error = reject_overflow(api, bad, 1)
        print(
            json.dumps({"case": "rejected", "tokens": len(full), "error": error}),
            file=log,
            flush=True,
        )
    result = probe.chat(api, request, nanoseconds=True)
    probe.check_counts(result, len(ids), True, probe.prefix(first_ids, ids))
    require(result["usage"]["completion_tokens"] == 1, "missing last position")
    print(
        json.dumps({"case": "limit", "tokens": len(ids), **result}),
        file=log,
        flush=True,
    )


def run(args, log):
    api = probe.Local(args.port)
    model = api.send("/v1/models")["data"][0]
    args.model = model["id"]
    ctx = model["meta"]["engine"]["seq_ctx"]
    args.seed, args.max_tokens, args.warm, args.edit = 1, 128, True, False
    body, ids, truth, fields = probe.prepare(api, args, probe.fit(api, args))
    old = probe.records(1)[1]
    require(api.send("/tokenize", body)["tokens"] == ids, "template mismatch")
    error = reject_overflow(api, body, ctx - args.tokens + 1)
    print(json.dumps({"case": "overflow", "error": error}), file=log, flush=True)

    def send(name, request, fp, common, expected):
        result = probe.chat(api, request, nanoseconds=True)
        row = {"case": name, "common": common, **fp, **result}
        row.update(
            probe.grade(
                result["answer"],
                result["stop"],
                expected,
                old[::-1] if name == "append" else old,
            )
        )
        print(json.dumps(row), file=log, flush=True)
        t = result["timings"]
        probe.check_counts(result, fp["tokens"], bool(t["cache_n"]), common)
        require(t["cache_n"] <= t["prefix_n"] <= common, "invalid prefix")
        require(
            result["stop"] == "stop"
            and result["answer"].strip()
            and result["visible_ttft_ns"],
            "incomplete output",
        )
        tokens = json.loads((args.out / "tokens.jsonl").read_text().splitlines()[-1])
        require(
            tokens["prompt_n"] == fp["tokens"]
            and len(tokens["ids"]) == t["predicted_n"],
            "wrong decode log",
        )
        print(
            name,
            fp["tokens"],
            t["cache_n"],
            row["correct"],
            result["visible_ttft_ns"] / 1e9,
            flush=True,
        )
        return row, tokens["ids"]

    first, generated = send("cold", body, fields, 0, truth)
    proof = verify_batches(
        (args.out / "server.log").read_text(), args.tokens, args.pages
    )
    rounds = list(map(json.loads, (args.out / "rounds.jsonl").read_text().splitlines()))
    require(rounds[0]["pos"] == args.tokens - 1, "missing last input in first decode")
    print(
        json.dumps({"case": "handoff", "decode_at": rounds[0]["pos"], **proof}),
        file=log,
        flush=True,
    )
    follow = {
        **body,
        "messages": body["messages"]
        + [
            {"role": "assistant", "content": first["answer"]},
            {
                "role": "user",
                "content": "Repeat those IDs in reverse service order. " + probe.FORMAT,
            },
        ],
    }
    rendered, warm_ids, _ = api.encode(follow)
    common = probe.prefix(ids + generated, warm_ids)
    require(common >= len(ids), "lost archive")
    append, _ = send(
        "append",
        follow,
        probe.fingerprint(follow, rendered, warm_ids),
        common,
        truth[::-1],
    )
    require(append["timings"]["cache_n"] > 0, "no append reuse")
    if args.tokens == 1000000:
        boundary(api, follow, warm_ids, ctx, log)
    cut = cancel(api, body, tokens=args.tokens)
    print(json.dumps({"case": "disconnect", **cut}), file=log, flush=True)
    resumed, new = send("resume", body, fields, cut["partial"] + 1, truth)
    require(
        first["answer"] == resumed["answer"] and new == generated,
        "post-cancel output drift",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tokens", type=int, choices=DEPTHS, required=True)
    parser.add_argument("--pages", type=int, choices=[256, 280], required=True)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    with (args.out / "capacity.jsonl").open("x") as log:
        run(args, log)
