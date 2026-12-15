"""SWARM replay v1. One client per fresh dedicated server. See README.md."""

import argparse
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from client import Client, check, report
from swarm_http import fits, lcp, p95, render, stream
from swarm_probe import events_summary, prompts


def scenario(args):
    if args.mode == "exchange":
        texts = {
            "P": " red" * args.parent,
            "B": " blue" * args.child,
            "C": " white" * 1978,
        }
        return texts, ["P", "B", "C", "P"] + (["B", "P"] if args.return_b else [])
    if args.mode == "handover":
        root = (
            Path(__file__).resolve().parents[2] / "bench/workloads/long250k.txt"
        ).read_text()
        texts = {
            "P": root,
            "B": " child" * 179978,
            "C": " other" * 1978,
            "A": " blue" * 11978,
            "D": " green" * 11978,
        }
        # B is only disposable in the one-shot case. Observe its return separately.
        return texts, [
            "P",
            "B",
            "C",
            "P",
            *(["B"] if args.return_b else []),
            "AD",
            "C",
            "P",
            "DA",
            "P",
        ]
    texts = prompts(args.mode, args.parent, args.child)
    return texts, ["P", "AB", "C", "P", args.order[:2], args.order[2], "P"]


def message(text):
    return [{"role": "user", "content": text}]


def append(messages, answer, result):
    return messages + [
        dict(
            answer,
            tool_calls=[
                {
                    "id": "run1",
                    "type": "function",
                    "function": {"name": "check", "arguments": "{}"},
                }
            ],
        ),
        {"role": "tool", "tool_call_id": "run1", "name": "check", "content": result},
    ]


def body(c, messages, output):
    return {
        "model": c.model,
        "messages": messages,
        "temperature": 0,
        "seed": 1,
        "max_tokens": output,
    }


def replay(c, args):
    check(args.width <= c.meta["seqs"], "width exceeds actual seats")
    if args.hints:
        check(c.meta.get("swarm") in ("shadow", "on"), "start an opt-in server")
    texts, waves = scenario(args)
    bodies = {k: body(c, message(v), args.output) for k, v in texts.items()}
    ids = {k: render(c, b) for k, b in bodies.items()}
    if args.mode == "handover":
        check(
            [len(ids[k]) for k in "PBC"] == [249978, 180000, 2000], "pressure lengths"
        )
    common = min(lcp(*ids.values()), *(len(s) - 1 for s in ids.values()))
    report(
        kind="plan",
        version=1,
        waves=waves,
        args=vars(args),
        common=common,
        lengths={k: len(v) for k, v in ids.items()},
    )
    generations, outputs, controls = {}, {}, {}
    parent_ids = ids["P"]
    rows, mismatches = [], []
    start = time.monotonic()
    with ThreadPoolExecutor(max_workers=args.width) as pool:
        for i, wave in enumerate(waves):
            before = time.monotonic()
            remaining = "".join(waves[i + 1 :])
            if i == 1 and args.append:
                # The worker result is a fixed, bounded local handle. Verify the
                # actual assistant turn and tool wrapper before dispatching A/B.
                new = body(
                    c,
                    append(
                        bodies["P"]["messages"],
                        outputs["P"],
                        "check complete, see artifact/check-v1",
                    ),
                    args.output,
                )
                new_ids = render(c, new)
                fits(new_ids, args.output, c.meta["seq_ctx"])
            if i == len(waves) - 1 and args.append:
                bodies["P"], ids["P"] = new, new_ids
            finished = [
                {"branch": k, "generation": v}
                for k, v in sorted(generations.items())
                if k not in wave + remaining
            ]

            def request(k, remaining=remaining, finished=finished, i=i, before=before):
                b = bodies[k].copy()
                if args.hints:
                    h = {
                        "workflow": 1,
                        "branch": k,
                        "soon": k in remaining,
                        "finished": finished,
                    }
                    if k in generations:
                        h["previous"] = generations[k]
                    if k != "P" and args.mode == "shared":
                        h["parent"] = {"branch": "P", "generation": generations["P"]}
                    if k == "P" and k in remaining and common >= 64:
                        h["fork_at"] = common
                    b["swarm"] = h
                begin = time.monotonic()
                answer, rec = stream(c, b, ids[k])
                rec.update(
                    kind="request",
                    wave=i,
                    agent=k,
                    start_s=begin - start,
                    end_s=time.monotonic() - start,
                    host_queue_ms=(begin - before) * 1000,
                )
                return k, answer, rec

            # Queue the short one-shot jobs first. Collect results in plan order.
            order = sorted(wave, key=lambda k: (k in remaining, len(ids[k])))
            results = {k: (answer, rec) for k, answer, rec in pool.map(request, order)}
            for k in wave:
                answer, rec = results[k]
                t = rec["timings"]
                if args.hints:
                    generations[k] = t["swarm"]["generation"]
                key = rec["input_sha256"]
                rec["equal_repeat"] = None
                if key in controls:
                    rec["equal_repeat"] = controls[key] == answer
                    if not rec["equal_repeat"]:
                        mismatches.append([i, k])
                controls[key] = answer
                if k == "P" and i:
                    # Keep intentional new work distinct from a missing cache
                    # and from an earlier checkpoint in a surviving cache.
                    prior = lcp(parent_ids, ids[k])
                    rec.update(
                        new_suffix=len(ids[k]) - prior,
                        prior_prompt_lcp=prior,
                        missing_prefix=max(0, prior - 1 - t["prefix_n"]),
                        checkpoint_gap=t["prefix_n"] - t["cache_n"],
                    )
                if k == "P":
                    parent_ids = ids[k]
                outputs[k] = answer
                rows.append(rec)
                report(**rec)
            if i == 0:
                primed = time.monotonic()
    elapsed = time.monotonic() - start
    returns = [r for r in rows if "new_suffix" in r]
    extra = sum(r["timings"]["prompt_n"] - 1 for r in returns if not r["new_suffix"])
    passed = not mismatches and (not args.strict_parent or not extra)
    timings = [r["timings"] for r in rows]
    report(
        kind="summary",
        cold_inclusive_s=elapsed,
        elapsed_after_prime_s=start + elapsed - primed,
        parent_complete_misses=sum(r["timings"]["cache_n"] == 0 for r in returns),
        parent_extra_read=extra,
        p95_return_ms=p95([r["wall_ms"] for r in returns]),
        predicted_per_second=sum(t["predicted_n"] for t in timings) / elapsed,
        prompt_read=sum(t["prompt_n"] for t in timings),
        pair_rounds=sum(t["pair_rounds"] for t in timings) // 2
        if all("pair_rounds" in t for t in timings)
        else None,
        **{
            k: sum(events_summary(t)[k] for t in timings)
            for k in events_summary(timings[0])
        },
        mismatches=mismatches,
        drained=c.drained(),
        passed=passed,
    )
    return int(not passed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--live", action="store_true", required=True)
    parser.add_argument("--port", type=int, default=8090)
    parser.add_argument("--width", type=int, choices=[1, 2], default=2)
    parser.add_argument(
        "--mode",
        choices=["compact", "shared", "independent", "exchange", "handover"],
        default="compact",
    )
    parser.add_argument("--parent", type=int, default=100000)
    parser.add_argument("--child", type=int, default=10000)
    parser.add_argument("--output", type=int, default=4)
    parser.add_argument("--order", default="CBA")
    parser.add_argument("--return-b", action="store_true")
    parser.add_argument("--hints", action="store_true")
    parser.add_argument("--append", action="store_true")
    parser.add_argument("--strict-parent", action="store_true")
    args = parser.parse_args()
    if sorted(args.order) != list("ABC") or not (
        1 <= args.port <= 65535
        and all(1 <= n <= 262144 for n in (args.output, args.parent, args.child))
    ):
        parser.error("invalid order, port or lengths")
    return replay(Client(args.port), args)


if __name__ == "__main__":
    raise SystemExit(main())
