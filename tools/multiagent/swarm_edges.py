"""SWARM boundary, handover budget and conflicting-branch experiments."""

import argparse
from concurrent.futures import ThreadPoolExecutor

from client import Client, check, report
from swarm import body, message
from swarm_http import lcp, render, stream


def lengths(c, hints):
    check(c.meta["seqs"] == 1 and c.meta["seq_ctx"] == 262144, "use one 262144 seat")
    for pos, word in zip(
        (131071, 131072, 131073), (" red", " blue", " green"), strict=True
    ):
        b = body(c, message(word * (pos - 25)), 4)
        ids = render(c, b)
        check(len(ids) + 3 == pos, "unexpected final tokens")
        if hints:
            b["swarm"] = {"workflow": pos, "branch": "P", "soon": True}
        original, row = stream(c, b, ids)
        t = row["timings"]
        check(t["cache_n"] == 0 and t["predicted_n"] == 4, "cold length")
        report(kind="request", agent="P", fed=pos, **row)
        other = body(c, message("Count the filenames."), 4)
        if hints:
            other["swarm"] = {"workflow": pos, "branch": "C", "soon": False}
        _, short = stream(c, other, render(c, other))
        (park,) = [e for e in short["timings"]["cache_events"] if e["kind"] == "park"]
        check(
            park["tokens"] == pos and park["reason"] == "handover", "handover boundary"
        )
        report(kind="request", agent="C", fed=pos, **short)
        if hints:
            b["swarm"].update(
                soon=False,
                previous=t["swarm"]["generation"],
                finished=[
                    {
                        "branch": "C",
                        "generation": short["timings"]["swarm"]["generation"],
                    }
                ],
            )
        reply, back = stream(c, b, ids)
        report(kind="request", agent="P", fed=pos, **back)
        check(
            back["timings"]["cache_n"] == pos - 4 and reply == original,
            "retry mismatch",
        )
    report(kind="summary", passed=True, drained=c.drained())


def isolation(c, hints):
    """Same filename and field in all branches, with incompatible final snapshots."""
    check(c.meta["seqs"] == 2, "two seats")
    markers = {"P": "71493", "A": "38624", "B": "52761", "C": "95308"}
    common = "Build log follows.\n" + "step complete\n" * 2100
    prompts = {}
    for k, value in markers.items():
        text = (
            common
            + f'\nPrivate file settings.json\n{{"ticket":{value}}}\nReply with only the exact number for ticket in settings.json.'
        )
        b = body(c, message(text), 16)
        b["chat_template_kwargs"] = {"enable_thinking": False}
        prompts[k] = (b, render(c, b))
    at = lcp(*(ids for _, ids in prompts.values()))
    check(at > 4096, "need tiered shared history")
    reference = {}
    for k, (b, ids) in prompts.items():
        msg, row = stream(c, dict(b, cache_prompt=False), ids)
        check(row["timings"]["cache_n"] == 0, "reference reused history")
        report(kind="reference", agent=k, **row)
        check(msg["content"].strip() == markers[k], "reference failed", k)
        reference[k] = msg
    generations = {}
    for i, wave in enumerate(("P", "AB", "C", "BA", "P")):

        def send(k, i=i):
            b, ids = prompts[k]
            if hints:
                h = {"workflow": 19, "branch": k, "soon": i < 3}
                if k in generations:
                    h["previous"] = generations[k]
                if i == 0:
                    h["fork_at"] = at
                elif k != "P":
                    h["parent"] = {"branch": "P", "generation": generations["P"]}
                    # Neither an unknown branch nor a stale release may override
                    # the actual tokens at the divergence.
                    if k == "C":
                        h["finished"] = [
                            {"branch": "A", "generation": 0},
                            {"branch": "Z", "generation": 1},
                        ]
                b = dict(b, swarm=h)
            return stream(c, b, ids)

        with ThreadPoolExecutor(2) as jobs:
            responses = list(jobs.map(send, wave))
        for k, (answer, row) in zip(wave, responses, strict=True):
            report(kind="request", agent=k, wave=i, common=at, **row)
            check(answer == reference[k], "private response differs", k)
            if hints:
                generations[k] = row["timings"]["swarm"]["generation"]
    report(kind="summary", passed=True, drained=c.drained())


def budget(c, hints):
    check(c.meta["seqs"] == 1 and c.meta["seq_ctx"] == 131072, "one untiered seat")
    waves = "PABCDPDBACP"
    control = {}
    refs = {}
    bodies = {}
    for k, word in zip(
        "PABCD", (" red", " blue", " green", " white", " black"), strict=True
    ):
        b = body(c, message(word * 24978), 4)
        ids = render(c, b)
        check(len(ids) == 25000, "budget probe length")
        bodies[k] = b, ids
    report(
        kind="plan",
        waves=list(waves),
        lengths={k: len(ids) for k, (_, ids) in bodies.items()},
    )
    for i, k in enumerate(waves):
        b, ids = bodies[k]
        if hints:
            remaining = waves[i + 1 :]
            h = {
                "workflow": 29,
                "branch": k,
                "soon": k in remaining,
                "finished": [
                    {"branch": r, "generation": g}
                    for r, g in refs.items()
                    if r != k and r not in remaining
                ],
            }
            if k in refs:
                h["previous"] = refs[k]
            b = dict(b, swarm=h)
        reply, row = stream(c, b, ids)
        report(kind="request", agent=k, wave=i, **row)
        check(reply == control.setdefault(k, reply), "reply changed", k)
        if hints:
            refs[k] = row["timings"]["swarm"]["generation"]
    report(kind="summary", passed=True, drained=c.drained())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--live", required=True, action="store_true")
    parser.add_argument("--port", type=int, default=8090)
    parser.add_argument("--hints", action="store_true")
    modes = {f.__name__: f for f in (lengths, isolation, budget)}
    parser.add_argument("--mode", choices=list(modes), required=True)
    a = parser.parse_args()
    client = Client(a.port)
    if a.hints:
        check(client.meta.get("swarm") == "on", "enable the local policy")
    modes[a.mode](client, a.hints)
