"""Fill each resident context or cross successive ring boundaries on loopback."""

import argparse
import hashlib
import json
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Barrier

from client import Client, check, report, validate
from rotation import TAGS, snapshot

TEMPLATE = {"chat_template_kwargs": {"enable_thinking": False}}
OUTPUT = 64


def targets(meta, edges):
    n, size, hot = (meta[k] for k in ("seqs", "seq_ctx", "kv_hot"))
    check(3 <= n <= 5 and meta["experimental_seqs"], "need resident rotation")
    check(size in (32768, 65536) and meta["total_ctx"] == n * size, "bad capacity")
    if not edges:
        return [[size - OUTPUT] * n]
    # The final prompt token is decoded at position length - 1.
    check(hot == 4096, "use --kv-hot 4096 for --edges")
    return [[hot * turn + (i + turn) % 3 for i in range(n)] for turn in (1, 2, 3)]


def prompt(c, tag, turn, length):
    prefix = f"Record {tag} number {turn}. Read the archive and ignore blank entries.\n"
    suffix = (
        f"\nEnd of archive. Write an 1800-word adventure about the airship {tag} "
        "exploring an isolated valley. Include dialogue and a detailed description "
        "of a mapmaker with a mysterious letter. Start with the opening scene."
    )
    count = 0
    for _ in range(4):
        content = prefix + " line" * count + suffix
        body = {"messages": [{"role": "user", "content": content}], **TEMPLATE}
        with c.open("/tokenize", body) as response:
            check(response.status == 200, response.status)
            tokens = json.load(response)["tokens"]
        if len(tokens) == length:
            digest = hashlib.sha256(json.dumps(tokens).encode()).hexdigest()
            report(tag=tag, turn=turn, length=length, rendered_sha256=digest)
            return body
        count += length - len(tokens)
    raise AssertionError(("cannot render exact input", tag, length))


def validate_trace(row, seq, length):
    trace = row["schedule"]
    check(trace["first_logits_sha256"], "missing first logits")
    pos = length - 1
    total = 0
    for t in trace["steps"]:
        check(t["seq"] == seq and t["width"] in (0, 1, 2), "seat or width")
        if t["width"] == 0:
            check(t["committed"] == 0, "prefill produced an answer token")
            continue
        total += t["committed"]
        check(t["pos"] == pos + total, "incorrect local position")
    check(total == len(row["ids"]) == OUTPUT, "missing or duplicate commits")
    check(row["prompt_n"] == length, "wrong prompt length")
    return trace["first_logits_sha256"], row["ids"]


def generate(c, body, seed):
    request = dict(
        body,
        model=c.model,
        max_tokens=OUTPUT,
        temperature=0,
        seed=seed,
        cache_prompt=True,
    )
    with c.open("/v1/chat/completions", request) as response:
        check(response.status == 200, response.status)
        result = json.load(response)
    t = result["timings"]
    validate(t, c.meta)
    check(
        result["usage"]["completion_tokens"] == t["predicted_n"] == OUTPUT,
        "early end",
        seed,
        t["predicted_n"],
    )
    return t, result["choices"][0]["message"]


def together(c, inputs, seed):
    n = len(inputs)
    gate = Barrier(n, timeout=15)

    def send(i):
        gate.wait()
        return generate(c, inputs[i], seed + i)

    maximum = 0
    with ThreadPoolExecutor(n) as pool:
        jobs = [pool.submit(send, i) for i in range(n)]
        while any(not job.done() for job in jobs):
            active, _, _ = snapshot(c.get("/slots"), n)
            maximum = max(maximum, active)
            time.sleep(0.02)
        replies = [job.result() for job in jobs]
    c.drained()
    check(maximum == n, "never occupied all seats", maximum)
    check(snapshot(c.get("/slots"), n) == (0, 0, 0), "failed to drain")
    return replies


def run(c, edges, path):
    groups = targets(c.meta, edges)
    if path:
        check(
            c.meta["test_schedule"] and (not path.exists() or path.stat().st_size == 0),
            "use --test-schedule with a fresh private log",
        )
    with c.request("Warm up.", 16, **TEMPLATE) as response:
        check(response.status == 200, response.status)
        response.read()
    c.drained()
    c.meta = c.get("/v1/models")["data"][0]["meta"]["engine"]
    for turn, lengths in enumerate(groups, 1):
        inputs = [prompt(c, TAGS[i], turn, length) for i, length in enumerate(lengths)]
        base = 100 * turn
        cold = together(c, inputs, base)
        solo = [generate(c, body, base + 10 + i) for i, body in enumerate(inputs)]
        warm = together(c, inputs, base + 20)
        n = len(inputs)
        check(sorted(t["seq"] for t, _ in cold) == list(range(n)), "seat reuse")
        rows = {}
        if path:
            records = [json.loads(line) for line in path.read_text().splitlines()]
            rows = {r["seed"]: r for r in records}
            check(
                len(rows) == len(records) == 1 + 3 * n * turn, "unexpected log entries"
            )
        for i, length in enumerate(lengths):
            first, answer = cold[i]
            seat = first["seq"]
            check(
                first["cache_n"] == 0 and first["prompt_n"] == length,
                "not a cold fill",
                seat,
            )
            for t, reply in (solo[i], warm[i]):
                check(
                    t["seq"] == seat
                    and t["cache_n"] == length - 1
                    and t["prompt_n"] == 1,
                    "prefix lost or moved",
                    seat,
                )
                check(reply == answer, "visible answer differs", seat)
            check(warm[i][0]["pair_rounds"] > 0, "missing warm pair", seat)
            if path:
                expected = validate_trace(rows[base + i], seat, length)
                for offset in (10, 20):
                    actual = validate_trace(rows[base + offset + i], seat, length)
                    check(actual == expected, "logits or IDs differ", seat, turn)
            report(
                turn=turn,
                seat=seat,
                input=length,
                output=OUTPUT,
                reused=warm[i][0]["cache_n"],
                pairs=warm[i][0]["pair_rounds"],
            )
    report(passed=True, edges=edges, checked_ids=bool(path), metrics=c.drained())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8090)
    parser.add_argument(
        "--edges", action="store_true", help="probe boundaries at 4K, 8K and 12K"
    )
    parser.add_argument("--token-log", type=Path)
    args = parser.parse_args()
    run(Client(args.port), args.edges, args.token_log)
