"""SWARM cancellation on a dedicated server. Disconnect after restore or during paired decode."""

import argparse
import time
from concurrent.futures import ThreadPoolExecutor

from chaos import PROMPTS, delta
from client import Client, check, report
from swarm import body, message
from swarm_http import digest, lcp, render, stream


def cut_counts(c, before):
    after = c.drained()
    check(
        after["requests_disconnected_total"] - before["requests_disconnected_total"]
        == 1,
        "expected exactly one disconnected stream",
    )
    return {
        name: int(after[key] - before[key])
        for name, key in (
            ("cached", "prompt_tokens_cached_total"),
            ("read", "prompt_tokens_total"),
            ("generated", "tokens_predicted_total"),
        )
    }


def restore(c, hints):
    """Fill all three parks, resume P on a sibling, close during the remaining prefill."""
    check(c.meta["seqs"] == 1 and c.meta["park"] == 3, "use one seat and three parks")
    common = " red" * 6500
    parent = body(c, message(common + " blue" * 2600), 4)
    branch = body(c, message(common + " gray" * 46000), 4)
    ids, child_ids = render(c, parent), render(c, branch)
    shared = lcp(ids, child_ids)
    check(shared > 4096 and shared + 1024 < len(ids), "wrong common prefix")
    if hints:
        parent["swarm"] = {
            "workflow": 41,
            "branch": "P",
            "soon": True,
            "fork_at": shared,
        }
    original, row = stream(c, parent, ids)
    report(kind="request", agent="P", common=shared, **row)
    if hints:
        gen = row["timings"]["swarm"]["generation"]
        branch["swarm"] = {
            "workflow": 41,
            "branch": "D",
            "parent": {"branch": "P", "generation": gen},
        }
        parent["swarm"] = {"workflow": 41, "branch": "P", "previous": gen}
    for k, word in zip("ABC", (" pink", " gold", " green"), strict=True):
        b = body(c, message(word * 1536), 4)
        if hints:
            b["swarm"] = {"workflow": 41, "branch": k}
        _, row = stream(c, b, render(c, b))
        t = row["timings"]
        report(kind="request", agent=k, **row)
        check(t["parked"] and not t["evicted_n"] and not t["unparked"], "fill failed")
    # Only the parked parent shares this prefix. Aggregate counts on a dedicated
    # server tell us whether the cancelled child had actually restored it.
    before = c.drained()
    with c.open("/v1/chat/completions", dict(branch, stream=True)) as r:
        check(r.status == 200 and c.metrics()["requests_pending"] == 1, "late cut")
    cut = cut_counts(c, before)
    report(kind="cut", agent="D", input_sha256=digest(child_ids), **cut)
    check(4096 <= cut["cached"] <= shared, "no restore before cut")
    check(
        cut["generated"] == 0 and 0 < cut["read"] < len(child_ids) - cut["cached"],
        "late cut",
    )
    answer, row = stream(c, parent, ids)
    report(kind="request", agent="P", **row)
    check(answer == original, "parent changed after cancellation")
    if hints:
        check(row["timings"]["prompt_n"] == 1, "lost protected parent")


def pair(c, hints):
    """Cancel one decoding client, verify the survivor and both later retries."""
    check(c.meta["seqs"] == 2, "use two seats")
    opts = {"thinking_budget_tokens": 1}

    def request(i, count, cold=False):
        b = body(c, message(PROMPTS[i]), count)
        b.update(opts)
        if cold:
            b["cache_prompt"] = False
        elif hints:
            b["swarm"] = {"workflow": 42, "branch": "AB"[i], "soon": True}
        return b

    def send(i, cold=False):
        b = request(i, 128, cold)
        answer, row = stream(c, b, render(c, b))
        report(kind="reference" if cold else "request", agent="AB"[i], **row)
        return answer, row["timings"]

    control = [send(i, True)[0] for i in range(2)]
    check(control[0] != control[1], "controls must differ")
    b = request(1, 2048)
    ids = render(c, b)
    before = c.drained()
    with ThreadPoolExecutor(1) as jobs:
        with c.open("/v1/chat/completions", dict(b, stream=True)) as r:
            delta(r)
            future = jobs.submit(send, 0)
            end = time.monotonic() + 12
            while c.metrics()["requests_pending"] != 2:
                check(time.monotonic() < end and not future.done(), "missing survivor")
                time.sleep(0.005)
            start = c.get("/slots")[0]["next_token"][0]["n_decoded"]
            # Duo gives the active answer its first 256 tokens before the
            # other prompt. Keep B alive beyond that point and require a
            # measured shared round on A at the end of the run.
            while c.get("/slots")[0]["next_token"][0]["n_decoded"] < start + 320:
                check(time.monotonic() < end and not future.done(), "no progress")
                time.sleep(0.005)
        answer, t = future.result()
    counts = cut_counts(c, before)
    report(kind="cut", agent="B", input_sha256=digest(ids), scope="pair", **counts)
    check(answer == control[0] and 128 < counts["generated"] < 2176, "survivor")
    if hints:
        check(t["pair_rounds"] > 0, "missing paired rounds")
    for i in (1, 0):
        check(send(i)[0] == control[i], "retry differs from cold control", i)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--port", type=int, default=8090)
    p.add_argument("--live", action="store_true", required=True)
    p.add_argument("--mode", choices=("restore", "pair"), required=True)
    p.add_argument("--hints", action="store_true")
    args = p.parse_args()
    client = Client(args.port)
    check(
        client.meta["kv_hot"] == 4096 and client.meta["seq_ctx"] == 65536,
        "use test ring",
    )
    if args.hints:
        check(client.meta.get("swarm") == "on", "enable the local policy")
    (restore if args.mode == "restore" else pair)(client, args.hints)
    report(kind="summary", passed=True, drained=client.drained())
