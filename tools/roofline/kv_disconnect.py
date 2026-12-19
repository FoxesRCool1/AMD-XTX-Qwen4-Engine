#!/usr/bin/env python3
"""Exercise the actual HTTP disconnect path against a private kv-replay server."""

import argparse
import http.client
import json
import re
import socket
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kv_capture import metrics, prepare, probe
from kv_report import digest

EVENT = re.compile(r"^kv cancel probe (\w+) (\d+) (\d+) (\d+) ([0-9.]+)$", re.MULTILINE)


def events(log):
    return [
        (kind, int(p), int(e), int(pin), float(t))
        for kind, p, e, pin, t in EVENT.findall(log)
    ]


def disconnect(api, body, tokens, log, when, start):
    """Observe command recording via stderr. The client never controls server state."""
    before = metrics(api.port)
    offset = log.stat().st_size

    def read():
        with log.open("rb") as f:
            f.seek(offset)
            return events(f.read().decode(errors="replace"))

    con = http.client.HTTPConnection("127.0.0.1", api.port, timeout=15)
    try:
        con.request(
            "POST",
            "/v1/chat/completions",
            probe.canonical({**body, "cache_prompt": False}),
            {"Content-Type": "application/json"},
        )
        response = con.getresponse()
        if (
            response.status != 200
            or int(response.getheader("x-prompt-tokens")) != tokens
        ):
            raise ValueError("bad prompt size")
        deadline = time.monotonic() + 145
        while time.monotonic() < deadline:
            hits = [r for r in read() if r[:2] == (when, start)]
            if hits:
                break
            time.sleep(0.005)
        else:
            raise TimeoutError(f"unobserved {when} {start}")
        cut = time.monotonic()
        con.sock.shutdown(socket.SHUT_RDWR)
        closed = time.monotonic()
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
            idle = time.monotonic()
            break
        time.sleep(0.01)
    else:
        raise TimeoutError("no idle response")
    pos = after["prompt_tokens_total"] - before["prompt_tokens_total"]
    trace = read()
    end = hits[0][2]
    complete = [t for k, _, e, _, t in trace if k == "complete" and e == end]
    if (
        pos != end
        or len(complete) != 1
        or not hits[0][4] <= cut <= closed < complete[0]
        or after["tokens_predicted_total"] != before["tokens_predicted_total"]
        or after["prompt_tokens_cached_total"] != before["prompt_tokens_cached_total"]
        or api.send("/slots")[0]["is_processing"]
    ):
        raise ValueError(f"unexpected progress or missed interval: {pos} {trace[-3:]}")
    return {
        "event": when,
        "start": start,
        "end": end,
        "pinned": hits[0][3],
        "marker_s": hits[0][4],
        "cut_s": cut,
        "closed_s": closed,
        "completed_s": complete[0],
        "idle_s": idle,
        "cancel_ms": (idle - cut) * 1000,
    }


def cancel_stream(api, body, tokens, phase):
    """Disconnect a queued request before its first batch, or a live decode."""
    before = metrics(api.port)
    if phase == "decode":
        # Ordinary SSE clients receive the first 64 bytes together. A short
        # RF answer can finish before the client sees any content at all.
        user = body["messages"][-1]
        extension = (
            "\nInstead of the short answer, print the integers 1 through 200, "
            "one per line in ascending order, starting now."
        )
        body = {
            **body,
            "messages": [
                *body["messages"][:-1],
                {**user, "content": user["content"] + extension},
            ],
        }
        tokens = len(api.send("/tokenize", body)["tokens"])

    def start(request):
        con = http.client.HTTPConnection("127.0.0.1", api.port, timeout=60)
        con.request(
            "POST",
            "/v1/chat/completions",
            probe.canonical({**request, "cache_prompt": False}),
            {"Content-Type": "application/json"},
        )
        response = con.getresponse()
        if (
            response.status != 200
            or int(response.getheader("x-prompt-tokens")) != tokens
        ):
            con.close()
            raise ValueError("unexpected stream")
        return con, response

    # A single slot makes queueing observable without any worker-side injection.
    blocker = start({**body, "max_tokens": 1}) if phase == "queued" else None
    try:
        con, response = start({**body, "max_tokens": 512})
        try:
            if blocker:
                if metrics(api.port)["requests_pending"] != 2:
                    raise ValueError("did not observe a queued request")
            else:
                for line in response:
                    if line.startswith(b"data:") and any(
                        c.get("delta", {}).get("content")
                        for c in json.loads(line[5:]).get("choices", [])
                    ):
                        break
                else:
                    raise ValueError("no visible decode")
            cut = time.monotonic()
            con.sock.shutdown(socket.SHUT_RDWR)
        finally:
            response.close()
            con.close()
        if blocker:
            done = probe.read_stream(blocker[1], cut)
            probe.check_counts(done, tokens, False, 0)
    finally:
        if blocker:
            blocker[1].close()
            blocker[0].close()
    while time.monotonic() - cut < 30:
        after = metrics(api.port)
        if after["requests_pending"] == 0:
            break
        time.sleep(0.01)
    predicted = after["tokens_predicted_total"] - before["tokens_predicted_total"]
    if (
        after["requests_pending"] != 0
        or after["requests_disconnected_total"]
        != before["requests_disconnected_total"] + 1
        or after["prompt_tokens_total"] - before["prompt_tokens_total"] != tokens
        or (predicted != 1 if blocker else not 0 < predicted < 512)
        or api.send("/slots")[0]["is_processing"]
    ):
        raise ValueError(f"{phase} cancellation mismatch: {before} {after}")
    return {
        "event": phase,
        "end": 0 if blocker else tokens,
        "cancel_ms": (time.monotonic() - cut) * 1000,
        "includes_blocker": bool(blocker),
        "predicted": predicted,
    }


def main():
    arg = argparse.ArgumentParser(description=__doc__)
    arg.add_argument("--port", type=int, required=True)
    arg.add_argument("--out", type=Path, required=True)
    arg.add_argument("--reference", type=Path, required=True)
    arg.add_argument("--pages", type=int, choices=(280, 440), required=True)
    arg.add_argument(
        "--late",
        action="store_true",
        help="Cut the last full RF500 batch and verify a fresh shorter request plus a warm continuation.",
    )
    arg.add_argument(
        "--phase", choices=["queued", "decode", "batch", "handoff", "late"]
    )
    args = arg.parse_args()
    api = probe.Local(args.port)
    args.tokens, args.max_tokens, args.seed, args.warm, args.edit, args.workload = (
        98592,
        8,
        1,
        True,
        False,
        "rf",
    )
    args.model = api.send("/v1/models")["data"][0]["id"]
    log = args.out / "server.log"
    if (
        f"sweep layout requested_pages={args.pages} effective_pages={args.pages} "
        not in log.read_text()
    ):
        raise ValueError("wrong layout")
    body, fields, _ = prepare(api, args)
    ref = json.loads((args.reference / "client.json").read_text())
    if fields["ids"] != ref["ids"] or ref["effective_pages"] != args.pages:
        raise ValueError("changed reference")

    def token_hash(p):
        return digest(
            json.loads((p / "tokens.jsonl").read_text().splitlines()[-1])["ids"]
        )

    token_ref = token_hash(args.reference)
    shrink = 57344 if args.pages == 280 else 90112
    cases = (
        ("batch", shrink - 8192),
        ("batch", shrink),
        ("record_mirror", 90112),
        ("handoff", 98304),
    )
    interrupted = body
    if args.phase:
        cases = ((args.phase, {"batch": shrink, "handoff": 98304}.get(args.phase, 0)),)
    if args.late or args.phase == "late":
        args.tokens = 500000
        args.max_tokens = 128
        interrupted, _, _ = prepare(api, args)
        cases = (("record_mirror", 491520),)
    for phase, p in cases:
        if phase in ("queued", "decode"):
            row = cancel_stream(api, interrupted, args.tokens, phase)
        else:
            row = disconnect(api, interrupted, args.tokens, log, phase, p)
        result = probe.chat(api, body, nanoseconds=True)
        probe.check_counts(result, ref["tokens"], False, 0)
        if (
            result["timings"]["prefix_n"]
            or result["timings"]["resume"] != "reset"
            or probe.sha(result["answer"].encode()) != ref["answer_sha256"]
            or token_hash(args.out) != token_ref
        ):
            raise ValueError(f"fresh request mismatch at {phase} {p}")
        row.update(
            {
                "tokens_sha": token_ref,
                "ids_sha": fields["ids"],
                "answer_sha": ref["answer_sha256"],
            }
        )
        with (args.out / "disconnect.jsonl").open("a") as f:
            print(json.dumps(row, sort_keys=True), file=f)
        print(phase, p, row["end"], row["cancel_ms"], flush=True)
        if args.late or args.phase:
            follow = {
                **body,
                "messages": body["messages"]
                + [
                    {"role": "assistant", "content": result["answer"]},
                    {"role": "user", "content": "Repeat the same answer."},
                ],
            }
            _, ids, _ = api.encode(follow)
            warm = probe.chat(api, follow, nanoseconds=True)
            probe.check_counts(
                warm, len(ids), True, ref["tokens"] + result["timings"]["predicted_n"]
            )
            if not warm["answer"].strip():
                raise ValueError("empty continuation")
            (args.out / "warm.json").write_text(json.dumps(warm, sort_keys=True))
            print(
                "continuation",
                warm["timings"]["cache_n"],
                warm["visible_ttft_ns"],
                flush=True,
            )


if __name__ == "__main__":
    main()
