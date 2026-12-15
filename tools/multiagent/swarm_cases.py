"""Replay two pinned, local comparison-tool regressions. Use a fresh loopback server."""

import argparse
import json
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from client import Client, check, report
from swarm import append, body, message
from swarm_history import CASES, FILE, ROOT, TEST, Snapshot
from swarm_http import digest, fits, render, stream


def options(items):
    return "\n".join(f"{i}. {item.rstrip()}" for i, item in enumerate(items))


def run(c, work, arm, seed):
    start = time.monotonic()
    elapsed = lambda: time.monotonic() - start
    name = work.name
    base = work.base
    rows = []
    feedback = (
        "One or more checks failed. Check omitted, explicit and conflicting values."
    )
    prefix = "Return only the requested JSON.\n" + work.inputs()
    edit = (
        "Choose one line to insert before "
        + work.case.anchor
        + "\n"
        + options(work.case.edits)
    )
    probe = "Choose a regression pair that fails on the original code.\n" + options(
        work.case.probes
    )
    graph = arm in ("serial", "pair", "hints")
    report(
        kind="snapshot",
        workflow=name,
        base=base,
        revision=work.case.revision,
        selection=[FILE, TEST],
        arm=arm,
        seed=seed,
        ceiling=896,
    )
    generations = {}

    def ask(node, task, attempt=1, history=None, reserve=0):
        messages = message(prefix + task) if history is None else history
        b = body(c, messages, 128 if graph else 448)
        b.update(
            seed=seed, temperature=0.25, chat_template_kwargs={"enable_thinking": False}
        )
        ids = render(c, b)
        fits(ids, b["max_tokens"], c.meta["seq_ctx"], reserve)
        if arm == "hints":
            h = {
                "workflow": seed,
                "branch": node,
                "soon": node == "P" and history is None,
            }
            if node in generations:
                h["previous"] = generations[node]
            if node in ("C", "P"):
                h["finished"] = [
                    {"branch": k, "generation": generations[k]}
                    for k in "AB"
                    if k in generations
                ]
            b["swarm"] = h
        response, row = stream(c, b, ids)
        if arm == "hints":
            generations[node] = row["timings"]["swarm"]["generation"]
        row.update(
            workflow=name, node=node, base=base, attempt=attempt, end_s=elapsed()
        )
        rows.append(row)
        report(**row)
        try:
            value = json.loads(response["content"])
        except json.JSONDecodeError:
            value = {}
        return value if isinstance(value, dict) else {}, messages, response

    def stage(node, value, attempt):
        if type(value) is not int or value not in range(3):
            return False
        ok = work.stage(node, value, attempt, base)
        report(
            kind="tool",
            workflow=name,
            node=node,
            attempt=attempt,
            base=base,
            status="verified" if ok else "rejected",
            evidence=[{"path": FILE, "digest": work.case.sha, "lines": [59, 85]}],
            artifact=work.state(work.root / node),
            test={"command": "read+matched", "exit": int(ok == (node == "B"))},
            unresolved=[] if ok else ["choice failed"],
        )
        return ok

    def finish(patch=None, reason=None, green=None):
        report(
            kind="summary",
            workflow=name,
            arm=arm,
            seed=seed,
            base=base,
            verified=patch is not None,
            reason=reason,
            green_s=green,
            reviewed_s=elapsed() if patch else None,
            first_change_s=min(
                (r["end_s"] for r in rows if r["node"] == ("A" if graph else "P")),
                default=None,
            ),
            end_s=elapsed(),
            patch_sha256=digest(patch) if patch else None,
            generated=sum(r["timings"]["predicted_n"] for r in rows),
            read=sum(r["timings"]["prompt_n"] for r in rows),
            drained=c.drained() if c else None,
        )
        return patch is not None

    if arm == "direct":

        def solve(node):
            return next(i for i in range(3) if stage(node, i, i + 1))

        patch = work.merge(solve("A"), solve("B"), base)
        return finish(patch, green=elapsed())
    if arm == "solo":
        task = edit + "\n" + probe + '\nReturn {"edit":index,"test":index}.'
        for attempt in (1, 2):
            v, _, _ = ask("P", task, attempt)
            a, b = v.get("edit"), v.get("test")
            if all([stage("A", a, attempt), stage("B", b, attempt)]):
                patch = work.merge(a, b, base)
                return finish(patch, green=elapsed())
            task += "\n" + feedback
        return finish(reason="solo verification")

    contract, original, reply = ask(
        "P", 'Name the function to change as {"function":"name"}.', reserve=2048
    )
    if contract.get("function") != "read":
        return finish(reason="contract")
    tasks = {"A": edit, "B": probe}
    choices = {}
    with (
        ThreadPoolExecutor(1 if arm == "serial" else 2) as jobs,
        ThreadPoolExecutor(2) as tools,
    ):

        def propose(node, attempt):
            task = tasks[node] + '\nReturn {"choice":index}.'
            if attempt == 2:
                task += " " + feedback
            value, _, _ = ask(node, task, attempt)
            i = value.get("choice")
            return i, tools.submit(stage, node, i, attempt)

        for attempt in (1, 2):
            todo = {
                k: jobs.submit(propose, k, attempt) for k in "AB" if k not in choices
            }
            for k, future in todo.items():
                index, verification = future.result()
                if verification.result():
                    choices[k] = index
            if len(choices) == 2:
                break
    if len(choices) != 2:
        return finish(reason="child verification")
    patch = work.merge(choices["A"], choices["B"], base)
    green = elapsed()
    merged = work.state(work.root / "merge")
    evidence = "Fails on base. Passed on candidate, including all controls.\n" + patch
    verdict, _, _ = ask(
        "C", evidence + '\nReview this patch. Return {"approve":true or false}.'
    )
    if verdict.get("approve") is not True:
        return finish(reason="review")
    join = append(
        original,
        reply,
        evidence + '\nReview approved. Return {"accept":true or false}.',
    )
    decision, _, _ = ask("P", "", 2, join)
    if decision.get("accept") is not True:
        return finish(reason="join")
    check(work.state(work.root / "merge") == merged, "changed after review")
    check(work.evaluate(work.root / "merge", choices["A"]), "final recheck")
    return finish(patch, green=green)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=CASES, required=True)
    parser.add_argument(
        "--arm", choices=("direct", "solo", "serial", "pair", "hints"), required=True
    )
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--port", type=int, default=8090)
    parser.add_argument("--live", action="store_true")
    args = parser.parse_args()
    client = None
    if args.arm != "direct":
        if (
            not args.live
            or not 1 <= args.port <= 65535
            or not 1 <= args.seed <= 2**32 - 1
        ):
            parser.error(
                "live arms require --live, a valid port and a positive u32 seed"
            )
        client = Client(args.port)
        if args.arm in ("pair", "hints"):
            check(client.meta["seqs"] == 2, "two seats required")
        if args.arm == "hints":
            check(client.meta.get("swarm") == "on", "enable the local policy")
    folder = ROOT / "target"
    folder.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder) as tmp:
        work = Snapshot(args.case, Path(tmp))
        return 0 if run(client, work, args.arm, args.seed) else 1


if __name__ == "__main__":
    raise SystemExit(main())
