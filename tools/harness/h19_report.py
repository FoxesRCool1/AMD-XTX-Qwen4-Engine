"""Reconcile H19 chat clocks, byte counts and exact traces from saved sessions."""

import argparse
import hashlib
import itertools
import json
import math
from collections import Counter
from pathlib import Path
from statistics import median

import h19
from session_state import database, read_object, saved, verified_pack_bytes

PARTS = {
    "store",
    "template_tokenize",
    "queue",
    "prefill",
    "decode",
    "tool",
    "check_copy",
    "transport",
    "other",
}


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()


def digest(value):
    return hashlib.sha256(compact(value)).hexdigest()


def timing(raw):
    row = json.loads(raw)
    ms = row["ms"]
    wall = row["wall_ms"]
    if (
        set(ms) != PARTS
        or not math.isfinite(wall)
        or wall <= 0
        or any(not math.isfinite(v) or v < 0 for v in ms.values())
        or not math.isclose(sum(ms.values()), wall, rel_tol=0.02)
        or type(row["server_timed"]) is not bool
        or (
            not row["server_timed"]
            and any(ms[k] for k in ("queue", "prefill", "decode"))
        )
    ):
        raise ValueError("invalid timeline")
    return row


def measure(history, records, live):
    with database(history) as db:
        events = db.execute(
            "select seq,kind,data,state from events order by seq"
        ).fetchall()
        timings = dict(db.execute("select seq,data from round_timings"))
    if set(timings) != {seq for seq, k, _, _ in events if k == "request"}:
        raise ValueError("missing or unexpected round")
    if len(records) != h19.REPEATS + 1 or events[0][1] != "snapshot":
        raise ValueError("incomplete session")
    objects = history.parent / "objects"
    setup = saved(history, events[0][3])
    initial = {*setup["tree"].values(), events[0][3]}
    with database(history) as db:
        root = read_object(history, db, events[0][3])
    initial.update(root.get("parts", {}).values())
    actual = sum(p.stat().st_size for p in objects.iterdir() if p.name not in initial)
    with database(history) as db:
        actual += verified_pack_bytes(db, initial)
    if actual != sum(r["object_bytes"] for r in records):
        raise ValueError("object growth mismatch")
    prompts, usage, checks = [], [], []
    walls, errors, inputs = [], [], []
    totals = Counter()
    seen = set()
    new = written = rounds = cold = 0
    pos = 1
    prior = setup
    for turn, record in enumerate(records):
        if not math.isfinite(record["wall_ms"]) or record["wall_ms"] <= 0:
            raise ValueError("invalid chat clock")
        start = pos
        elapsed = 0.0
        count = passed = 0
        request = None
        while pos < len(events) and events[pos][0] <= record["commit"]:
            seq, kind, data, key = events[pos]
            pos += 1
            event = json.loads(data)
            if seq != pos or event["turn_id"] != turn + 1:
                raise ValueError("wrong turn or sequence")
            if turn:
                written += len(data.encode())
                new += len(data.encode())
            if kind == "request":
                if request is not None:
                    raise ValueError("missing reply")
                request = event["request_id"]
                prompts.append(event["prompt"])
                raw = timings[seq]
                row = timing(raw)
                ms = row["ms"]
                if row["round"] != count or row["server_timed"] != live:
                    raise ValueError("invalid timeline")
                count += 1
                elapsed += row["wall_ms"]
                if turn:
                    totals.update(ms)
                    written += len(raw.encode())
                    new += len(raw.encode())
            if kind == "reply":
                if not request or event["request_id"] != request:
                    raise ValueError("unmatched reply")
                request = None
                u = event["usage"]
                usage.append(u)
                if live:
                    if turn and u["prompt_tokens_details"]["cached_tokens"] <= 0:
                        raise ValueError("cold measured round")
                    if turn:
                        inputs.append(u["prompt_tokens"])
                    for name, field in (
                        ("queue", "queue_ms"),
                        ("prefill", "prompt_ms"),
                        ("decode", "predicted_ms"),
                    ):
                        if ms[name] != event["timings"][field]:
                            raise ValueError("server timing mismatch")
            if kind == "tool_end":
                out = event["output"]
                checks.append(
                    [out.get(k) for k in ("snapshot", "valid", "passed", "exit")]
                )
                passed += int(out.get("passed") is True and out.get("valid") is True)
                artifact = out.get("artifact")
                if artifact and artifact not in seen:
                    path = objects / artifact
                    if h19.digest(path) != artifact:
                        raise ValueError("damaged check artifact")
                    seen.add(artifact)
                    if turn:
                        new += path.stat().st_size
        if (
            pos == start
            or events[start][1] != "user"
            or seq != record["commit"]
            or kind != "turn"
            or request
            or record["turn"] != turn
            or not count
        ):
            raise ValueError("missing or incomplete turn")
        state = saved(history, key)
        if (
            state["tree"] != setup["tree"]
            or state["messages"][-1]["content"] != record["answer"]
        ):
            raise ValueError("unexpected edit or answer")
        if turn:
            for field in ("messages", "tests"):
                old = prior[field]
                if state[field][: len(old)] != old:
                    raise ValueError("unexpected history rewrite")
                new += sum(len(compact(v)) for v in state[field][len(old) :])
            written += record["object_bytes"]
            rounds += count
            walls.append(record["wall_ms"])
            errors.append(abs(elapsed / record["wall_ms"] - 1))
            if passed != 1 or count != 2 or record["answer"].strip() != "PASS":
                totals["failed_turns"] += 1
        else:
            cold = count
        prior = state
    if (
        pos != len(events)
        or len(prompts) != len(usage)
        or state["counters"]["calls"] != len(prompts)
    ):
        raise ValueError("incomplete request ledger")
    wall = sum(walls)
    return {
        "files": len(setup["tree"]),
        "setup_rounds": cold,
        "setup_cached": usage[0].get("prompt_tokens_details", {}).get("cached_tokens"),
        "warm_usage": digest(usage[cold:]),
        "rounds": rounds,
        "prompts": digest(prompts),
        "messages": digest(state["messages"]),
        "usage": digest(usage),
        "checks": digest(checks),
        "failed_turns": totals["failed_turns"],
        "input_range": [min(inputs), max(inputs)] if inputs else None,
        "turn_ms": [round(x, 3) for x in walls],
        "median_ms": round(median(walls), 3),
        "mean_round_ms": round(wall / rounds, 3),
        "mean_ms": {k: round(totals[k] / rounds, 4) for k in sorted(PARTS)},
        "max_error_pct": round(100 * max(errors), 5),
        "non_model_pct": round(
            100 * (1 - (totals["prefill"] + totals["decode"]) / wall), 4
        )
        if live
        else None,
        "written_bytes": written,
        "new_bytes": new,
        "ratio": round(written / new, 4),
    }


def cell(dest, depth, files, arm, live=True):
    tag = f"{depth}-{files}-{arm}"
    path = dest / tag
    (history,) = path.glob("state/**/history.sqlite")
    records = [
        json.loads(line) for line in (path / "turns.jsonl").read_text().splitlines()
    ]
    result = measure(history, records, live)
    if result["files"] != files:
        raise ValueError("wrong tree size")
    if live:
        warm = json.loads((dest / (tag + "-warmup.json")).read_text())
        if (
            warm["after"]["power_dpm_force_performance_level"] != "high"
            or warm["usage"]["prompt_tokens_details"]["cached_tokens"] != 0
            or abs(result["input_range"][0] - depth) > 1024
        ):
            raise ValueError("wrong clock, cache or depth")
    return result


def compare(before, after, depth):
    failed = []
    for field in (
        "files",
        "setup_rounds",
        "rounds",
        "prompts",
        "messages",
        "usage",
        "warm_usage",
        "checks",
    ):
        if before[field] != after[field]:
            failed.append(field)
    if any(v["failed_turns"] for v in [before, after]):
        failed.append("check")
    if any(v["max_error_pct"] > 2 for v in [before, after]):
        failed.append("timeline")
    if after["written_bytes"] > 2 * after["new_bytes"]:
        failed.append("bytes")
    if depth == 4000 and after["non_model_pct"] > 10:
        failed.append("non_model")
    return failed


def report(root, dest):
    manifest = json.loads((dest / "build.json").read_text())
    for name in ("server", "timed-cli", "after-cli", "h19.py"):
        path = Path(h19.__file__) if name == "h19.py" else root / name
        if h19.digest(path) != manifest[name]:
            raise ValueError("changed build or driver")
    guards = sorted(dest.glob("guard*"))
    if guards != [dest / "guard-0", dest / "guard-1"]:
        raise ValueError("missing sweeps")
    engine = None
    for guard in guards:
        build = (guard / "build").read_text().split()[0]
        if (guard / "diagnostic.log").read_bytes() or build != manifest["server"]:
            raise ValueError("bad guard")
        actual = json.loads((guard / "models").read_text())["data"][0]["meta"]["engine"]
        if engine is not None and actual != engine:
            raise ValueError("changed engine settings")
        engine = actual
    settings = {
        k: engine[k]
        for k in (
            "seq_ctx",
            "kv_hot",
            "seqs",
            "prefill_chunk_tokens",
            "kv",
            "spec_depth",
        )
    }
    if list(settings.values()) != [131072, 65536, 1, 1024, "q8_0", 2]:
        raise ValueError("wrong engine settings")
    settings["model"] = engine["ngram"]["primary_sha256"]
    cells = {}
    for depth, files in itertools.product(h19.DEPTHS, h19.SIZES):
        before, after = (cell(dest, depth, files, arm) for arm in ("timed", "after"))
        if before["setup_cached"] != 0 or after["setup_cached"] != 0:
            raise ValueError("warm setup")
        cells[f"{depth}-{files}"] = {
            "timed": before,
            "after": after,
            "failed": compare(before, after, depth),
        }
    return {
        "build": manifest,
        "settings": settings,
        "cells": cells,
        "passed": all(not v["failed"] for v in cells.values()),
    }


def breakdown(rounds):
    """Keep unknown model waits out of the measured shares and show their cost."""
    split = [r for r in rounds if r["server_timed"]]
    wall = math.fsum(r["wall_ms"] for r in split)
    ms = {k: math.fsum(r["ms"][k] for r in split) for k in sorted(PARTS)}
    return {
        "requests": len(rounds),
        "server_timed": len(split),
        "unsplit_ms": round(
            math.fsum(r["wall_ms"] for r in rounds if not r["server_timed"]), 3
        ),
        "split_wall_ms": round(wall, 3),
        "split_ms": {k: round(v, 3) for k, v in ms.items()},
        "split_pct": {k: round(100 * v / wall, 4) for k, v in ms.items()}
        if wall
        else None,
    }


def cohorts(root, dest):
    """Repeat H15's independent evidence and grade audit, including interruptions."""
    import cohort

    plan = cohort.verified(root, dest)
    if (
        not plan["exact"]
        or plan["tiers"] != ["quick", "local", "gym"]
        or any(
            plan[k] for k in ("self_test", "edit_handles", "close_turns", "repo_tools")
        )
    ):
        raise ValueError("unexpected cohort plan")
    gate = cohort.report(root, dest)
    for name, block in gate["blocks"].items():
        sessions, rounds, loads = 0, [], []
        for history in sorted(
            (dest / name).glob("jobs/*/*/after/state/**/history.sqlite")
        ):
            with database(history) as db:
                requests = {
                    r[0]
                    for r in db.execute("select seq from events where kind='request'")
                }
                rows = dict(db.execute("select seq,data from round_timings"))
                # H15 unloads before each trial. The first request's model
                # load is already inside the completion wait (transport).
                load = dict(
                    db.execute(
                        "select seq-1,json_extract(data,'$.timings.load_ms') from events where kind='reply'"
                    )
                )
            if not requests or requests != set(rows):
                raise ValueError("missing cohort timing")
            sessions += 1
            for seq, raw in rows.items():
                row = timing(raw)
                rounds.append(row)
                if row["server_timed"]:
                    if not 0 <= load[seq] <= row["ms"]["transport"] + 1:
                        raise ValueError("unexpected server load time")
                    loads.append(load[seq])
        modes = block["pairs"].values()
        if 2 * sessions != block["trials"] or len(rounds) != sum(
            m["totals"]["rounds"][1] for m in modes
        ):
            raise ValueError("missing cohort session")
        block["timeline"] = {"sessions": sessions, **breakdown(rounds)}
        block["timeline"]["load_in_transport_ms"] = round(math.fsum(loads), 3)
        for mode in modes:
            # Keep per-task identities in the private evidence.
            del mode["resolved_by_task"]
            for change in mode["changed"]:
                change["key"] = digest(change["key"])
    return gate


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("dest", type=Path)
    parser.add_argument("--cohorts", type=Path)
    args = parser.parse_args()
    result = report(args.root, args.dest)
    if args.cohorts:
        gate = cohorts(args.root, args.cohorts)
        result["cohorts"] = gate
        result["passed"] &= not gate["flag"]
    print(json.dumps(result, indent=2, sort_keys=True, allow_nan=False))
    raise SystemExit(int(not result["passed"]))
