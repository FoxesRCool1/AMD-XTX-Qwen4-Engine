"""Loopback only. Use a fresh, dedicated server for each profile."""
import argparse
import hashlib
import json
from pathlib import Path
import random
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "multiagent"))
from client import Client, check, report, validate

TEMPLATE = {"enable_thinking": False}
VAULTS = ["amber", "basalt", "cobalt", "delta"]


def post(c, endpoint, obj):
    with c.open(endpoint, obj) as response:
        check(response.status == 200, endpoint, response.status)
        return json.load(response)


def rendered(c, text):
    req = dict(messages=[dict(role="user", content=text)], chat_template_kwargs=TEMPLATE)
    prompt = post(c, "/apply-template", req)["prompt"]
    return len(post(c, "/tokenize", {"content": prompt})["tokens"])


def parent(c, length, edge):
    rng = random.Random(731 + length)
    codes = [str(rng.randrange(100000, 999999)) for _ in VAULTS]
    # Distinct synthetic filler, four cold facts and no external dataset.
    words = "cloud lake river trail field rain snow bird tree moon sun wind".split()
    parts = [f"Read the following log for job {length}.\n"]
    prev = 0
    for i, frac in enumerate([.03, .10, .25, .4, .94]):
        n = int(length * frac)
        parts.append(" ".join(rng.choices(words, k=n-prev)))
        prev = n
        if i < 4:
            parts.append(f"\nThe access code for the {VAULTS[i]} vault is {codes[i]}.\n")
    start = "".join(parts)
    question = "\nReturn only the six-digit access codes for amber, basalt, cobalt and delta in that order, separated by spaces."
    target = length - 2 if edge else length
    missing = target - rendered(c, start+question)
    check(missing >= 0, "increase length", missing)
    text = start + " hill" * missing + question
    check(rendered(c, text) == target, target, "token length")
    return text, codes


def measure(c, name, text, n, codes=()):
    t0 = time.perf_counter()
    first = timings = None
    content = ""
    with c.request(text, n, stream=True, chat_template_kwargs=TEMPLATE) as response:
        check(response.status == 200, response.status, name)
        for line in response:
            if not line.startswith(b"data:"):
                continue
            if line[5:].strip() == b"[DONE]":
                break
            msg = json.loads(line[5:])
            timings = msg.get("timings") or timings
            for choice in msg.get("choices", []):
                part = choice.get("delta", {}).get("content")
                if part:
                    if first is None:
                        first = time.perf_counter() - t0
                    content += part
    elapsed = time.perf_counter() - t0
    check(first is not None and timings, "incomplete stream", name)
    validate(timings, c.meta)
    digest = hashlib.sha256(content.encode()).hexdigest()
    recall = [code in content for code in codes]
    report(turn=name, visible_s=first, wall_s=elapsed, sha256=digest,
           recall=recall, timings=timings)
    check(all(recall), "incomplete recall", name, recall)
    return digest, timings


def run(c, length, edge, cycles, warm):
    check(length+64 <= c.meta["seq_ctx"], length, c.meta["seq_ctx"])
    text, codes = parent(c, length, edge)
    n = 3 if edge else 48
    codes = [] if edge else codes
    expected, t = measure(c, "P0", text, n, codes)
    check(t["cache_n"] == 0 and t["prompt_n"] == length-(2 if edge else 0), t)
    if edge:
        check(t["predicted_n"] == 3, t)
    if warm:
        answer, _ = measure(c, "warm", text, n, codes)
        check(answer == expected, "warm response changed")
    for i in range(cycles):
        for side in ("A", "B"):
            word = " green" if side == "A" else " blue"
            _, side_t = measure(c, f"{side}{i}", word * 1520 + "\nName the color.", 4)
            if edge and c.meta["seqs"] == 1:
                event, = [e for e in side_t["cache_events"] if e["kind"] == "park"]
                check(event["tokens"] == length and event["handed"] == (length > c.meta["kv_hot"]), event)
            if side == "B" and c.meta["seqs"] == 2:
                measure(c, f"C{i}", " orange"*1632 + "\nName the color.", 4)
            answer, _ = measure(c, f"P{side}{i}", text, n, codes)
            check(answer == expected, "return response changed", side)
    report(passed=True, metrics=c.drained())


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--port", type=int, required=True)
    p.add_argument("--length", type=int, default=8192)
    p.add_argument("--cycles", type=int, default=1)
    p.add_argument("--edge", action="store_true", help="target fed length instead of prompt length")
    p.add_argument("--warm", action="store_true")
    args = p.parse_args()
    if args.cycles < 1:
        p.error("--cycles must be positive")
    run(Client(args.port), args.length, args.edge, args.cycles, args.warm)
