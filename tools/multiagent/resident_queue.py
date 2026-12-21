"""Exercise FIFO admission, slow readers, disconnects and reuse on loopback."""

import argparse
import json
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack

from chaos import delta
from client import Client, check, report
from rotation import TAGS, prompt, snapshot

PLAIN = {"cache_prompt": True, "chat_template_kwargs": {"enable_thinking": False}}


def wait_for(c, n, case, predicate):
    end = time.monotonic() + 15
    while True:
        t = time.monotonic()
        v = c.get("/slots")
        a, q, w = snapshot(v, n)
        if predicate(v, a, q):
            report(
                case=case,
                t=t,
                capacity=n,
                active=a,
                queued=q,
                pending=a + q,
                width=w,
                tasks=[r["id_task"] for r in v],
                decoded=[r["next_token"][0]["n_decoded"] for r in v],
            )
            return v
        check(t < end, "no progress", case, v)
        time.sleep(0.005)


def read(r):
    parts = []
    t = None
    for line in r:
        if not line.startswith(b"data:"):
            continue
        chunk = line[5:].strip()
        if chunk == b"[DONE]":
            break
        x = json.loads(chunk)
        check("error" not in x, x)
        if x.get("timings"):
            t = x["timings"]
        if x.get("choices"):
            parts.append(x["choices"][0]["delta"].get("content") or "")
    else:
        raise AssertionError("unfinished SSE stream")
    check(t and t["pair_rounds"] > 0, "successor never paired", t)
    return "".join(parts), t


def run(c):
    n = c.meta["seqs"]
    check(3 <= n <= 5 and c.meta["experimental_seqs"], "enable --experimental-seqs")
    with c.request("Warm up.", 16, **PLAIN) as r:
        check(r.status == 200, r.status)
        r.read()
    c.meta = c.get("/v1/models")["data"][0]["meta"]["engine"]
    before = c.drained()
    first = int(before["requests_total"]) + 1
    queued = ["FOXTROT", "NOTSENT", "GOLF"]
    limits = [333, 77, 241]
    with ExitStack() as stack, ThreadPoolExecutor(3) as pool:

        def start(tag, count):
            link = ExitStack()
            response = link.enter_context(
                c.request(prompt(tag), count, stream=True, **PLAIN)
            )
            check(response.status == 200, "admission", response.status)
            return link, response

        # Only read the first delta. Other clients must keep progressing
        # while these readers leave the response bodies untouched.
        active = []
        for tag in TAGS[:n]:
            link, response = start(tag, 2048)
            stack.enter_context(link)
            delta(response)
            active.append(link)
        full = wait_for(c, n, "full", lambda rows, a, q: a == n and q == 0)
        tasks = [row["id_task"] for row in full]
        check(sorted(tasks) == list(range(first, first + n)), tasks)
        futures = []
        for index, tag in enumerate(queued):
            futures.append(pool.submit(start, tag, limits[index]))
            rows = wait_for(
                c,
                n,
                f"queue+{index + 1}",
                lambda v, a, q, expected=index + 1: a == n and q == expected,
            )
            check(tasks == [row["id_task"] for row in rows], "active job evicted")
        if n == 5:
            with c.request("overflow") as busy:
                check(
                    busy.status == 503
                    and "request queue full" in json.load(busy)["error"]["message"],
                    "expected queue cap",
                )
        links = [f.result(timeout=12) for f in futures]
        for link, _ in links:
            stack.enter_context(link)
        links[1][0].close()
        time.sleep(0.12)
        slow = wait_for(c, n, "slow", lambda v, a, q: a == n and q == 3)
        check(
            all(
                row["next_token"][0]["n_decoded"] > old["next_token"][0]["n_decoded"]
                for row, old in zip(slow, full)
            ),
            "slow readers blocked other jobs",
        )
        for i, k in enumerate([0, 2]):
            active[i].close()
            seat = tasks.index(first + i)
            expect = first + n + k
            rows = wait_for(
                c,
                n,
                f"reuse-{i}",
                lambda v, a, q, seat=seat, expect=expect: v[seat]["id_task"] == expect,
            )
            tasks[seat] = expect
            check(
                tasks == [r["id_task"] for r in rows],
                "FIFO or stable seat",
                tasks,
                rows,
            )
        remaining = wait_for(c, n, "queue-drained", lambda v, a, q: q == 0 and a == n)
        check(
            all(r["id_task"] != first + n + 1 for r in remaining),
            "cancelled request assigned",
        )
        replies = {k: read(links[k][1]) for k in [0, 2]}
    after = c.drained()
    check(
        after["requests_total"] - before["requests_total"] == n + 3,
        "accepted jobs",
        after,
    )
    check(
        after["requests_disconnected_total"] - before["requests_disconnected_total"]
        == n + 1,
        "disconnect count",
        after,
    )
    for k, (response, t) in replies.items():
        stats, control = c.chat(prompt(queued[k]), limits[k], **PLAIN)
        check(
            response == control["content"] and t["predicted_n"] == stats["predicted_n"],
            "successor changed",
            k,
        )
    _, retry = c.chat(prompt(TAGS[0]), 80, **PLAIN)
    check(
        TAGS[0] in retry["content"] and all(t not in retry["content"] for t in queued),
        "stale response",
    )
    check(snapshot(c.get("/slots"), n) == (0, 0, 0), "slots after drain")
    report(passed=True, seqs=n, metrics=c.drained())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8090)
    run(Client(parser.parse_args().port))
