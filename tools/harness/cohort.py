"""Run frozen development pairs on the local XTX. Use a fresh output directory."""

import argparse
import json
import os
import sys
import time
from collections import Counter
from pathlib import Path

import census_history
import cohort_evidence as evidence
import cohort_speed as speed
import cohort_tasks as tasks
import cohort_trial as trial
import common
import gate
import h14_report
import quality as q
import session_state

FROZEN = {
    "quick": "131f0dcf5232905a697360fccf9fa8356f3e70b2efdb44c83ff40436ffa095c0",
    "local": "fe0c1670503bf7a1d7cc95246acd9256d6df13da427d77a2446d8a1b325c29b7",
    "gym": "895803edba7ceca51d2929f4063a06d3a52f1202eb168757217671eff2c2e416",
}


def plan(
    root, tiers, test, exact, edit_handles=False, close_turns=False, repo_tools=False
):
    if repo_tools and (test or edit_handles or close_turns):
        raise ValueError("compare repository tools alone")
    if close_turns and (test or edit_handles):
        raise ValueError("compare turn closing alone")
    if edit_handles and (test or not {"quick", "local"}.intersection(tiers)):
        raise ValueError("edit handles require a paired local tool comparison")
    bins = {"before": "before-cli", "after": "before-cli" if test else "after-cli"}
    if test:
        bins["fault"] = bins["before"]
    paths = [root / name for name in {*bins.values(), "server"}]
    paths.extend([Path(__file__), speed.matrix.GUARD])
    paths.extend(
        Path(m.__file__)
        for m in (
            tasks,
            trial,
            evidence,
            speed,
            gate,
            q,
            q.gym,
            speed.matrix,
            h14_report,
            session_state,
            census_history,
            common,
        )
    )
    result = {
        "tiers": list(tiers),
        "self_test": test,
        "exact": exact or test,
        "bins": bins,
        "seed": tasks.SEED,
        "effort": "high",
        "stable": True,
        "edit_handles": edit_handles,
        "close_turns": close_turns,
        "repo_tools": repo_tools,
        "sha256": {p.name: q.checksum(p) for p in paths},
        "model": q.load(Path("docs/harness/h14.json"))["manifest"]["model"],
        "chunks": 1024,
        "kv_hot": trial.KV_HOT,
        "blocks": {},
    }
    if (
        not repo_tools
        and not close_turns
        and not edit_handles
        and result["sha256"]["before-cli"] == result["sha256"].get("after-cli")
    ):
        result["exact"] = True
    for tier in tiers:
        inputs, limits = tasks.inputs(tier)
        metadata = [t.metadata() for t in inputs]
        if q.digest(metadata) != FROZEN[tier]:
            raise ValueError("changed frozen tier")
        repeats = 5 if test and tier == "quick" else 1
        for rep in range(repeats):
            result["blocks"][f"{tier}-{rep + 1}"] = {
                "tier": tier,
                "tasks": metadata,
                "limits": limits,
                "order": list(tasks.schedule(tier, inputs, rep, test)),
            }
    return result


def verified(root, out):
    saved = q.load(out / "plan.json")
    spec = plan(
        root,
        saved["tiers"],
        saved["self_test"],
        saved["exact"],
        saved["edit_handles"],
        saved["close_turns"],
        saved["repo_tools"],
    )
    if spec != saved:
        raise ValueError("frozen plan changed")
    return spec


def bank_for(block):
    rows, _ = tasks.inputs(block["tier"])
    return {t.key: t for t in rows}


def run_block(root, out, name):
    spec = verified(root, out)
    block = spec["blocks"][name]
    dest = out / name
    if Path(os.environ["DECISION_SERVER"]).resolve() != (root / "server").resolve():
        raise ValueError("unexpected server")
    if q.load(dest / "controls.json") != q.digest(block):
        raise ValueError("unverified controls")
    bank = bank_for(block)
    for key, mode, arm in block["order"]:
        path = dest / "jobs" / key / mode / arm
        trial.trial(
            path,
            root / spec["bins"][arm],
            bank[key],
            mode,
            block["limits"],
            arm,
            edit_handles=spec["edit_handles"] and mode == "local" and arm == "after",
            close_turns=spec["close_turns"] and arm == "after",
            repo_tools=spec["repo_tools"] and mode == "local" and arm == "after",
        )


def record_block(dest, spec, block):
    if q.load(dest / "controls.json") != q.digest(block):
        raise ValueError("unverified controls")
    return evidence.records(
        dest, {**spec, "limits": block["limits"]}, block["order"], bank_for(block)
    )


def run(
    root,
    out,
    tiers,
    test,
    exact,
    edit_handles=False,
    close_turns=False,
    repo_tools=False,
):
    since = int(time.time())
    spec = plan(root, tiers, test, exact, edit_handles, close_turns, repo_tools)
    out.mkdir()
    q.write(out / "plan.json", spec)
    for name, block in spec["blocks"].items():
        print(name, "starting", flush=True)
        started = time.monotonic()
        dest = out / name
        dest.mkdir()
        tasks.controls(block["tier"])
        q.write(dest / "controls.json", q.digest(block))
        guard_start = time.monotonic()
        speed.guarded(
            root / "server",
            dest / "guard",
            [sys.executable, __file__, root, out, "--block", name],
            since,
            PF_MAX_TOK=str(spec["chunks"]),
            KV_HOT=str(spec["kv_hot"]),
        )
        guard_end = time.monotonic()
        rows = record_block(dest, spec, block)
        evidence.grade(dest, block["tier"], rows, bank_for(block))
        wall = time.monotonic() - started
        q.write(
            dest / "finish.json",
            {
                "grades": q.checksum(dest / "grades.json"),
                "wall_s": round(wall, 3),
                "guard_s": round(guard_end - guard_start, 3),
            },
        )
        print(
            name, "clean, clocks auto, graded in", round(wall, 2), "s total", flush=True
        )
    return report(root, out)


def comparisons(rows, tier, keys, exact, test):
    stats = {}
    failed = False
    for mode in tasks.TIERS[tier]:
        for arm in (
            ["after", "fault"]
            if test and tier == "quick" and mode == "pipe"
            else ["after"]
        ):
            pairs = [(rows[k, mode, "before"], rows[k, mode, arm]) for k in keys]
            result = gate.agents(pairs)
            for name in ("calls_by_tool", "failures_by_tool"):
                totals = []
                for i in range(2):
                    by_tool = Counter()
                    for pair in pairs:
                        by_tool.update(pair[i][name])
                    totals.append(dict(by_tool))
                result[name] = totals
            result["invalid"] = [
                sum(not pair[i]["valid"] for pair in pairs) for i in range(2)
            ]
            if arm == "fault":
                result["injections"] = sum(b["injected"] for a, b in pairs)
                failed |= not result["flag"] or not result["injections"]
            else:
                failed |= result["flag"] or (exact and bool(result["changed"]))
            failed |= any(result["invalid"])
            stats[f"{mode}-{arm}"] = result
    return stats, failed


def report(root, out):
    spec = verified(root, out)
    blocks = {}
    if set(spec["blocks"]) != {d.name for d in out.iterdir() if d.is_dir()}:
        raise ValueError("missing or unexpected blocks")
    # Keep repeat comparisons separate. Never count them as independent tasks.
    first = {}
    for name, block in spec["blocks"].items():
        dest = out / name
        finish = q.load(dest / "finish.json")
        if finish["grades"] != q.checksum(dest / "grades.json"):
            raise ValueError("changed grades")
        rows = evidence.graded(dest, record_block(dest, spec, block))
        tier = block["tier"]
        keys = [t["key"] for t in block["tasks"]]
        stats, failed = comparisons(rows, tier, keys, spec["exact"], spec["self_test"])
        if (spec["edit_handles"] or spec["repo_tools"]) and "pipe-after" in stats:
            failed |= bool(stats["pipe-after"]["changed"])
        drift = []
        if spec["self_test"]:
            for (key, mode, arm), row in rows.items():
                if arm == "fault":
                    continue
                label = (tier, key, mode)
                discrete = {k: v for k, v in row.items() if k != "wall_s"}
                if first.setdefault(label, discrete) != discrete:
                    drift.append([key, mode, arm])
        blocks[name] = {
            **finish,
            "pairs": stats,
            "trials": len(rows),
            "repeat_drift": drift,
            "flag": failed
            or bool(drift)
            or (tier == "quick" and finish["wall_s"] >= 900),
        }
    return {
        "plan_sha256": q.digest(spec),
        "sha256": spec["sha256"],
        "seed": spec["seed"],
        "tiers": {t: FROZEN[t] for t in spec["tiers"]},
        "kv_hot": spec["kv_hot"],
        "edit_handles": spec["edit_handles"],
        "close_turns": spec["close_turns"],
        "repo_tools": spec["repo_tools"],
        "blocks": blocks,
        "flag": any(b["flag"] for b in blocks.values()),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "root", type=Path, help="directory with server, before-cli and after-cli"
    )
    parser.add_argument("out", type=Path)
    parser.add_argument("--tier", choices=[*tasks.TIERS, "all"], default="quick")
    parser.add_argument(
        "--edit-handles", action="store_true", help="H16 on the local after arm only"
    )
    parser.add_argument(
        "--repo-tools", action="store_true", help="H18 on the local after arm only"
    )
    parser.add_argument(
        "--close-turns", action="store_true", help="H17 on the after arm only"
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="H15 A/A and quick fault controls using before-cli",
    )
    parser.add_argument(
        "--exact", action="store_true", help="require identical discrete agent traces"
    )
    parser.add_argument("--block", help=argparse.SUPPRESS)
    parser.add_argument(
        "--plan",
        action="store_true",
        help="show frozen inputs and order without running",
    )
    args = parser.parse_args()
    tiers = list(tasks.TIERS) if args.tier == "all" else [args.tier]
    if args.block:
        run_block(args.root, args.out, args.block)
        return 0
    operation = plan if args.plan else run
    paths = [args.root] if args.plan else [args.root, args.out]
    result = operation(
        *paths,
        tiers,
        args.self_test,
        args.exact,
        args.edit_handles,
        args.close_turns,
        args.repo_tools,
    )
    print(json.dumps(result, indent=2, sort_keys=True, allow_nan=False))
    return int(result.get("flag", False))


if __name__ == "__main__":
    os.umask(0o077)
    raise SystemExit(main())
