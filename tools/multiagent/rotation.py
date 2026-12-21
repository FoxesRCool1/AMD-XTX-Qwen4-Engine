"""Check resident rotation and greedy or seeded parity on a fresh loopback server."""

import argparse
import json
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Barrier

from client import Client, check, report, validate

TAGS = ("ALPHA", "BRAVO", "CHARLIE", "DELTA", "ECHO")


def snapshot(rows, n):
    check(len(rows) == n, "capacity", rows)
    active = sum(row["is_processing"] for row in rows)
    queued = rows[0]["queued"]
    width = sum(row["is_decoding"] for row in rows)
    check(0 <= width <= min(2, active) and queued >= 0, rows)
    tasks = set()
    for seat, row in enumerate(rows):
        check(
            [
                row[k]
                for k in (
                    "id",
                    "capacity",
                    "active",
                    "queued",
                    "pending",
                    "decode_width",
                )
            ]
            == [seat, n, active, queued, active + queued, width],
            row,
        )
        check(
            0
            <= row["n_prompt_tokens_cache"]
            <= row["n_prompt_tokens_processed"]
            <= row["n_prompt_tokens"],
            row,
        )
        task = row["id_task"]
        if row["is_processing"]:
            check(task > 0 and task not in tasks, "job on two seats", rows)
            tasks.add(task)
        else:
            check(
                not task
                and not row["is_decoding"]
                and not row["n_prompt_tokens"]
                and not row["next_token"][0]["n_decoded"],
                "stale state",
                row,
            )
    return active, queued, width


def prompt(tag):
    return (
        f"{tag} is a project identifier. Output 1500 distinct Python assignments, one per line. "
        f"Use the prefix {tag}_ for each name and the integers from 1 to 1500 in order. "
        "Never use a loop. Start the code now and keep writing until the last assignment."
    )


def stream(c, i, limit, temperature, gate=None):
    if gate:
        gate.wait()
    content = []
    stamps = []
    ids = set()
    usage = stats = None
    with c.open(
        "/v1/chat/completions",
        {
            "model": c.model,
            "messages": [{"role": "user", "content": prompt(TAGS[i])}],
            "max_tokens": limit,
            "temperature": temperature,
            "seed": 100 + i,
            "top_k": 20,
            "top_p": 0.95,
            "cache_prompt": True,
            "stream": True,
            "stream_options": {"include_usage": True},
            "chat_template_kwargs": {"enable_thinking": False},
        },
    ) as r:
        check(r.status == 200, r.status)
        for line in r:
            if not line.startswith(b"data:"):
                continue
            chunk = line[5:].strip()
            if chunk == b"[DONE]":
                break
            event = json.loads(chunk)
            check("error" not in event, event)
            ids.add(event["id"])
            if event.get("timings"):
                stats = event["timings"]
            if event.get("usage"):
                usage = event["usage"]
            if event["choices"]:
                text = event["choices"][0]["delta"].get("content")
                if text:
                    stamps.append(time.monotonic())
                    content.append(text)
        else:
            raise AssertionError("missing [DONE]")
    check(len(ids) == 1 and stamps and stats and usage, "incomplete stream")
    validate(stats, c.meta)
    check(usage["completion_tokens"] == stats["predicted_n"] == limit, stats)
    check(usage["prompt_tokens"] == stats["cache_n"] + stats["prompt_n"], usage)
    text = "".join(content)
    check(
        TAGS[i] in text and not any(k in text for k in TAGS if k != TAGS[i]),
        "unexpected tag",
        i,
    )
    return {
        "first": stamps[0],
        "last": stamps[-1],
        "text": text,
        "id": ids.pop(),
        "timings": stats,
    }


def parity(path, n):
    rows = [json.loads(line) for line in path.read_text().splitlines()]
    check(len(rows) == 1 + 2 * n, "use a new private token log for each test")
    for seed in range(100, 100 + n):
        solo, live = [r for r in rows if r["seed"] == seed]
        a, b = solo["schedule"], live["schedule"]
        check(
            a["first_logits_sha256"]
            and a["first_logits_sha256"] == b["first_logits_sha256"],
            "first logits",
            seed,
        )
        check(solo["ids"] == live["ids"], "token mismatch", seed)
        ticks = b["steps"]
        check(len({t["seq"] for t in ticks}) == 1, "seat changed", seed)
        check(
            sum(t["committed"] for t in ticks) == len(live["ids"]), "commit count", seed
        )
        check(
            any(t["paired"] for t in ticks) and all(t["width"] <= 2 for t in ticks),
            "pair",
            seed,
        )


def run(c, temperature, path):
    n = c.meta["seqs"]
    check(
        3 <= n <= 5 and c.meta["experimental_seqs"] and c.meta["max_decode_width"] == 2,
        "enable resident rotation",
    )
    if path:
        check(
            c.meta["test_schedule"] and (not path.exists() or path.stat().st_size == 0),
            "need --test-schedule with a fresh log",
        )
    # The admitted cache budget replaces the configured upper bound at load.
    with c.request("Warm up the model.", 16) as r:
        check(r.status == 200, r.status)
        r.read()
    c.meta = c.get("/v1/models")["data"][0]["meta"]["engine"]
    check(c.meta["total_ctx"] == c.meta["seq_ctx"] * n, c.meta["total_ctx"])
    limits = [129, 192, 161, 185, 151]
    controls = [stream(c, i, limits[i], temperature) for i in range(n)]
    c.drained()
    gate = Barrier(n, timeout=10)
    samples = []
    with ThreadPoolExecutor(n) as pool:
        jobs = [
            pool.submit(stream, c, i, limits[i], temperature, gate) for i in range(n)
        ]
        while any(not job.done() for job in jobs):
            t = time.monotonic()
            rows = c.get("/slots")
            active, queued, width = snapshot(rows, n)
            check(active + queued <= n, rows)
            if active == n:
                samples.append((t, rows, width))
            time.sleep(0.005)
        results = [job.result() for job in jobs]
    c.drained()
    check(snapshot(c.get("/slots"), n) == (0, 0, 0), "slots left behind")
    start = max(r["first"] for r in results)
    end = min(r["last"] for r in results)
    full = [(rows, width) for t, rows, width in samples if start <= t <= end]
    check(
        start < end and len(full) > 1 and any(w == 2 for _, w in full),
        "no common paired output",
    )
    check(len({r["id"] for r in results}) == n, "duplicate ID")
    check(
        sorted(r["timings"]["seq"] for r in results) == list(range(n)), "missing seat"
    )
    for i, r in enumerate(results):
        stats = r["timings"]
        j = stats["seq"]
        check(r["text"] == controls[i]["text"], "changed output", i)
        check(
            stats["pair_rounds"] > 0 and not stats["parked"] and not stats["unparked"],
            "job did not stay resident",
            i,
        )
        tasks = {rows[j]["id_task"] for rows, _ in full}
        decoded = [rows[j]["next_token"][0]["n_decoded"] for rows, _ in full]
        check(
            len(tasks) == 1 and decoded == sorted(decoded) and decoded[-1] > decoded[0],
            "no progress",
            j,
        )
        report(
            request=r["id"],
            seat=j,
            task=tasks.pop(),
            pairs=stats["pair_rounds"],
            advance=decoded[-1] - decoded[0],
        )
    if path:
        parity(path, n)
    report(
        passed=True,
        seqs=n,
        temperature=temperature,
        overlap_s=end - start,
        checked_ids=bool(path),
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8090)
    parser.add_argument(
        "--sample", action="store_true", help="use separate reproducible random streams"
    )
    parser.add_argument(
        "--token-log", type=Path, help="path of the server's fresh private test log"
    )
    args = parser.parse_args()
    run(Client(args.port), 0.7 if args.sample else 0, args.token_log)
