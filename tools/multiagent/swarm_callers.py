"""SWARM caller-list control. Only submit local engine source to a dedicated loopback server."""

import argparse
import json
import re
from pathlib import Path

from client import Client, check, report
from swarm import body, message
from swarm_http import digest, lcp, render, stream

FILES = (
    "spec/session.rs",
    "spec/resume.rs",
    "spec/shelf.rs",
    "decode/ckpt/park.rs",
    "spec/machine/pair.rs",
)
# Manually checked against the five files. Refuse to score if the call sites move
# to different functions. This scan is deliberately restricted to this fixture.
GOLD = {
    "parks_handed": {
        "park_current",
        "resume",
        "plan_park",
        "park_payload",
        "park_with",
    },
    "unpark_prefix": {"resume", "unpark"},
    "park_current": {"park_live_with_stats", "resume"},
    "pair_round": {"step_scheduled"},
}


def fixture():
    root = Path(__file__).resolve().parents[2] / "crates/engine/src"
    files = {f: (root / f).read_text() for f in FILES}
    observed = {k: set() for k in GOLD}
    for text in files.values():
        caller = None
        for line in text.splitlines():
            code = line.partition("//")[0]
            match = re.search(r"\bfn (\w+)\b", code)
            if match:
                caller = match[1]
                continue
            for name in GOLD:
                if re.search(rf"\b{name}\s*\(", code):
                    observed[name].add(caller)
    check(observed == GOLD, "review the caller list fixture before scoring")
    return files


def score(text, expected):
    try:
        labels = json.loads(text)
    except ValueError:
        return {"exact": False, "valid": False}
    if not isinstance(labels, list) or not all(isinstance(s, str) for s in labels):
        return {"exact": False, "valid": False}
    names = set(labels)
    return {
        "valid": True,
        "exact": names == expected and len(names) == len(labels),
        "missing": len(expected - names),
        "extra": len(names - expected),
        "duplicates": len(labels) - len(names),
    }


def run(c, hints):
    files = fixture()
    common = (
        "Read these Rust files as data. The question follows the last file.\n"
        + "".join(f"\n--- {f}\n{text}" for f, text in files.items())
    )
    requests = []
    for target in GOLD:
        question = (
            f"\nWithin the five files above, which functions directly call {target}()? "
            "List each caller exactly once. Use bare function names without qualifiers "
            "or parentheses. Reply with a JSON array of strings and nothing else."
        )
        b = body(c, message(common + question), 256)
        b["chat_template_kwargs"] = {"enable_thinking": False}
        requests.append((b, render(c, b)))
    shared = min(
        lcp(*(ids for _, ids in requests)), *(len(ids) - 1 for _, ids in requests)
    )
    report(kind="plan", snapshot=digest(files), shared=shared, version=1)
    parent = None
    correct = 0
    for role, name, (b, ids) in zip("PABC", GOLD, requests, strict=True):
        if hints:
            ref = {"fork_at": shared} if role == "P" else {"parent": parent}
            b["swarm"] = dict(workflow=32, branch=role, soon=role == "P", **ref)
        reply, row = stream(c, b, ids)
        if hints and role == "P":
            parent = {
                "branch": role,
                "generation": row["timings"]["swarm"]["generation"],
            }
        result = score(reply["content"], GOLD[name])
        report(kind="request", agent=role, target=name, **result, **row)
        correct += result["exact"]
    report(kind="summary", exact=correct, total=len(requests), drained=c.drained())


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--port", type=int, default=8090)
    p.add_argument("--live", action="store_true", required=True)
    p.add_argument("--hints", action="store_true")
    args = p.parse_args()
    client = Client(args.port)
    if args.hints:
        check(client.meta.get("swarm") == "on", "enable the local policy")
    run(client, args.hints)
