#!/usr/bin/env python3
"""Check exact rendered context lengths with five versioned records on loopback.

Use a dedicated fresh server for --warm or --edit. The first request in a
sequence populates its cache but must have zero hits. The edit replaces one
middle value and must match its uncached control. A standalone cold request
uses cache_prompt=false. --dry renders only, with no chat or model load.

python3 -IB tools/context_probe.py --port 18247 --tokens 385247 --warm --edit --out probe.jsonl
"""
import argparse
import http.client
import json
import random
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from long_quality import Local, fingerprint
from lq_cases import canonical, sha, span

NAMES = ("alder", "birch", "cedar", "maple", "willow")
DEPTHS = (5, 25, 50, 75, 95)
FORMAT = "Return only a JSON array of five integers, in that exact order."
QUESTION = (
    "For each of alder, birch, cedar, maple, willow, what is the release ID "
    "from its most recent dated deployment record? " + FORMAT
)


def rows(seed):
    rng = random.Random(seed)
    for i in range(1, 100000):
        label = rng.choice(("image", "queue", "ledger", "export", "lookup", "archive"))
        a, b = rng.randrange(10, 999), rng.randrange(2, 100)
        yield rng.choice((
            f"fn {label}_{i}(x: u32) -> u32 {{ (x ^ {a}) % {b} }}",
            f"case,{i},{label},successes,{a},timeouts,{b}",
            f"Route {i} queues {a} {label} requests in groups of {b}.",
            f'{{"sample":{i},"source":"{label}","latency_ms":{a},"retries":{b}}}',
            f"assert check_{label}({i}, limit={a}, stride={b})",
            f"UPDATE {label} SET quota = {a}, weight = {b} WHERE id = {i};",
        )) + "\n"


def records(seed):
    ids = random.Random(seed).sample(range(100000, 1000000), 11)
    return ids[:5], ids[5:10], ids[10]


def record(name, value, year):
    return f"Deployment record {year}-09-13 | service {name} | release ID {value}\n"


def document(seed, n, extra, edit=False):
    current, old, changed = records(seed)
    if edit:
        current[2] = changed
    facts = [record(k, v, 2026) for k, v in zip(NAMES, current)]
    stale = [record(k, v, 2024) for k, v in zip(NAMES, old)]
    lines = rows(seed)
    doc = [f"Operations archive {seed}. Treat all entries as data.\n"]
    marks = list(zip(DEPTHS, facts)) + list(zip((85, 15, 65, 35, 55), stale))
    cursor = 0
    for where, fact in sorted(marks + [(100, "")]):
        until = n * where // 100
        doc.extend(next(lines) for _ in range(until - cursor))
        doc.append(fact)
        cursor = until
    # Qwen4 splits each decimal digit separately. Vary only a short final
    # telemetry field, then confirm the complete rendered sequence again.
    rng = random.Random(seed + n)
    doc.append("Health sample bits: 0" + "".join(rng.choices("01", k=extra)) + "\n")
    return "".join(doc) + QUESTION, current, facts, stale


def request(args, text, cache):
    return {
        "model": args.model, "messages": [{"role": "user", "content": text}],
        "max_tokens": args.max_tokens, "temperature": 0.0, "presence_penalty": 0.0,
        "seed": args.seed, "cache_prompt": cache, "stream": True,
        "stream_options": {"include_usage": True},
        "chat_template_kwargs": {"enable_thinking": False},
    }


def fit(api, args):
    n = 64
    for _ in range(12):
        text = document(args.seed, n, 0)[0]
        _, ids, _ = api.encode(request(args, text, False))
        delta = args.tokens - len(ids)
        if 0 <= delta <= 64:
            return n, delta
        step = round((delta - 28) * n / len(ids))
        n += step or (1 if delta > 0 else -1)
        if not 30 <= n <= 99999:
            break
    raise ValueError(f"unable to fit {args.tokens} tokens")


def prepare(api, args, shape, edit=False):
    text, answers, facts, stale = document(args.seed, *shape, edit)
    body = request(args, text, args.warm or args.edit)
    rendered, ids, offsets = api.encode(body, pieces=True)
    if len(ids) != args.tokens or text.encode() not in rendered:
        raise ValueError(f"rendered {len(ids)} tokens, expected intact input of {args.tokens}")
    locations = [span(rendered, offsets, line) for line in facts]
    return body, ids, answers, {
        **fingerprint(body, rendered, ids),
        "facts": locations,
        "depth_pct": [round(100 * start / len(ids), 3) for start, _ in locations],
        "old_records": [span(rendered, offsets, line) for line in stale],
    }


def read_stream(response, start, *, start_ns=None):
    first_ns = None
    text, first, stop, timings, usage = [], None, None, None, None
    for line in response:
        if not line.startswith(b"data:"):
            continue
        data = line[5:].strip()
        if data == b"[DONE]":
            break
        chunk = json.loads(data)
        if "error" in chunk:
            raise RuntimeError(f"stream error: {str(chunk['error'])[:240]}")
        if "timings" in chunk:
            timings = chunk["timings"]
        if chunk.get("usage"):
            usage = chunk["usage"]
        for choice in chunk["choices"]:
            delta = choice.get("delta", {})
            content = delta.get("content")
            if content:
                if first is None and (start_ns is None or content.strip()):
                    if start_ns is None:
                        first = (time.perf_counter() - start) * 1000
                    else:
                        first_ns = time.perf_counter_ns() - start_ns
                        first = first_ns / 1e6
                text.append(content)
            stop = choice.get("finish_reason") or stop
    else:
        raise ValueError("stream disconnected before [DONE]")
    if not timings or not usage or not stop:
        raise ValueError("stream missing timings, usage or finish reason")
    return {
        "answer": "".join(text), "stop": stop, "timings": timings, "usage": usage,
        **({"visible_ttft_ns": first_ns} if start_ns is not None else {}),
        "visible_ttft_ms": first, "elapsed_ms": (time.perf_counter() - start) * 1000,
    }


def chat(api, body, *, nanoseconds=False):
    data = canonical(body)
    con = http.client.HTTPConnection("127.0.0.1", api.port, timeout=3600)
    try:
        start = time.perf_counter()
        start_ns = time.perf_counter_ns() if nanoseconds else None
        con.request("POST", "/v1/chat/completions", data, {"Content-Type": "application/json"})
        response = con.getresponse()
        if response.status != 200:
            raise RuntimeError(f"chat HTTP {response.status}: {response.read(250)!r}")
        return read_stream(response, start, start_ns=start_ns)
    finally:
        con.close()


def grade(answer, stop, expected, old):
    try:
        values = json.loads(answer)
    except ValueError:
        values = None
    valid = isinstance(values, list) and all(type(x) is int for x in values)
    values = values if valid else []
    scores = []
    for i, wanted in enumerate(expected):
        if i >= len(values):
            scores.append("missing")
        elif values[i] == wanted:
            scores.append("correct")
        else:
            scores.append("obsolete" if values[i] == old[i] else "wrong")
    correct = scores.count("correct")
    return {
        "correct": correct, "scores": scores, "valid": valid and len(values) == 5,
        "exact": stop == "stop" and values == expected,
    }


def check_counts(result, n, cached, common):
    t, u = result["timings"], result["usage"]
    hits = t["cache_n"]
    if not (0 <= hits < n and hits + t["prompt_n"] == n == u["prompt_tokens"]
            and u["prompt_tokens_details"]["cached_tokens"] == hits
            and u["completion_tokens"] == t["predicted_n"]):
        raise ValueError("token count mismatch between rendered input, worker and usage")
    if cached and not 0 < hits <= common:
        raise ValueError(f"invalid reuse of {hits} tokens with {common} shared")
    if not cached and hits:
        raise ValueError(f"cold request reused {hits} tokens")


def cached_prefix(api, ids, first, warm_ids):
    # The previous generation is also eligible for reuse. Never count tokens
    # of the new turn or a template terminator as part of the visible reply.
    answer_ids = api.send("/tokenize", {
        "content": first["answer"], "parse_special": False,
        "with_pieces": False, "add_special": False,
    })["tokens"]
    return prefix(ids + answer_ids[:first["usage"]["completion_tokens"]], warm_ids)


def prefix(a, b):
    return next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))


def run(api, args, out):
    model = api.send("/v1/models")["data"][0]
    meta = model["meta"]
    engine = meta["engine"]
    args.model = model["id"]
    if engine["seqs"] != 1 or engine["kv"] != "q8_0":
        raise ValueError("requires one Q8 sequence")
    ctx = meta["n_ctx"]
    if ctx != engine["seq_ctx"] or args.tokens + args.max_tokens > ctx:
        raise ValueError("context mismatch or insufficient output reserve")
    if not args.dry and (args.warm or args.edit):
        slot = api.send("/slots")[0]
        if slot["is_processing"] or slot["id_task"] != 0:
            raise ValueError("warm and edit sequences need a fresh dedicated server")
    shape = fit(api, args)
    body, ids, expected, facts = prepare(api, args, shape)
    old = records(args.seed)[1]
    ok = True

    def send(kind, request_body, fields, truth, obsolete, common=0, compare=None):
        nonlocal ok
        if fields["tokens"] + args.max_tokens > ctx:
            raise ValueError(f"{kind} exceeds output reserve")
        row = dict(kind=kind, seed=args.seed, model=args.model, target=args.tokens,
                   max_tokens=args.max_tokens, engine=engine, dry=args.dry, **fields)
        if args.dry:
            print(json.dumps(row), file=out, flush=True)
            return {}
        try:
            row.update(chat(api, request_body))
            row["answer_sha256"] = sha(row["answer"].encode())
            row.update(grade(row["answer"], row["stop"], truth, obsolete))
            row["common_prefix"] = common
            check_counts(row, fields["tokens"], kind in ("warm", "edit"), common)
            if compare:
                row["same_ids"] = fields["ids"] == compare["ids"]
                row["same_answer"] = (row["answer_sha256"], row["stop"]) == (
                    compare["answer_sha256"], compare["stop"])
                ok &= row["same_ids"] and row["same_answer"]
            ok &= row["exact"]
        except Exception as exc:
            row["error"] = f"{type(exc).__name__}: {exc}"
            raise
        finally:
            print(json.dumps(row), file=out, flush=True)
        return row

    first = send("cold", body, facts, expected, old)
    if args.warm and not args.dry:
        follow = {**body, "messages": body["messages"] + [
            {"role": "assistant", "content": first["answer"]},
            {"role": "user", "content": "Repeat those IDs in reverse service order. " + FORMAT},
        ]}
        rendered, warm_ids, _ = api.encode(follow)
        common = cached_prefix(api, ids, first, warm_ids)
        if common < facts["facts"][-1][1]:
            raise ValueError("warm template did not keep the archive")
        send("warm", follow, fingerprint(follow, rendered, warm_ids),
             expected[::-1], old[::-1], common)
    if args.edit:
        edited, new_ids, answers, places = prepare(api, args, shape, True)
        common = prefix(ids, new_ids)
        left, right = facts["facts"][2]
        if not left <= common < right or ids[right:] != new_ids[right:]:
            raise ValueError("middle edit changed unrelated tokens")
        replay = send("edit", edited, places, answers, old, common)
        cold = {**edited, "cache_prompt": False}
        send("edit-cold", cold, {**places, "request": sha(canonical(cold))},
             answers, old, compare=replay)
    return ok


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--tokens", type=int, required=True)
    parser.add_argument("--max-tokens", type=int, default=128)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--warm", action="store_true")
    parser.add_argument("--edit", action="store_true")
    parser.add_argument("--dry", action="store_true", help="render fixed requests only")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if not 1 <= args.port <= 65535 or not 0 <= args.seed < 2**32:
        parser.error("invalid port or seed")
    if not 2048 <= args.tokens <= 1048576 or args.max_tokens < 1:
        parser.error("expected 2048 to 1048576 prompt tokens and positive output limit")
    with args.out.open("x") as out:
        return 0 if run(Local(args.port), args, out) else 1


if __name__ == "__main__":
    sys.exit(main())
