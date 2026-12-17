"""Development tasks through the real agent on one server. Every attempt is kept."""

import json
import os
import random
import sqlite3
import subprocess
import sys
import tempfile
import time
from collections import defaultdict
from contextlib import closing
from pathlib import Path

import common
import evaluate

sys.path.insert(0, str(common.REPO / "tools/harness"))
from session_state import saved  # noqa: E402

CATALOG = ["--tool-catalog", str(common.CATALOG)]
ARMS = {"R0": [], "A": ["--tool-routing", "core"], "B": ["--tool-routing", "all", *CATALOG],
        "C": ["--tool-routing", "bm25", *CATALOG], "D": ["--tool-routing", "blink", *CATALOG],
        "E": ["--tool-routing", "hybrid", *CATALOG],
        "E-K3": ["--tool-routing", "hybrid", "--tool-cache", "k3", *CATALOG]}
SHADOW = {"shadow": ["--tool-routing", "shadow", *CATALOG]}
SEEDS = (11, 29)
LIMIT = 120


def graded(task, answer, files):
    """The check runs in the same kind of sandbox as the agent's own checks."""
    rule = task["grade"]
    if rule.get("answered"):
        return bool(answer.strip())
    if "contains" in rule:
        return all(x in answer for x in rule["contains"])
    with tempfile.TemporaryDirectory() as tmp:
        for name, data in files.items():
            (Path(tmp) / name).write_bytes(data)
        cmd = ["/usr/bin/bwrap", "--unshare-all", "--unshare-user", "--die-with-parent", "--ro-bind", "/usr", "/usr",
               "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib", "/lib64",
               "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--ro-bind", tmp, "/work", "--chdir", "/work",
               "--", "/usr/bin/python3", "-B", "-c", rule["python"]]
        return subprocess.run(cmd, capture_output=True, timeout=20, check=False).returncode == 0


def trial(task, arm, seed, port):
    with tempfile.TemporaryDirectory() as tmp:
        project = Path(tmp) / "project"
        project.mkdir()
        for name, text in task["files"].items():
            (project / name).write_text(text)
        cli = common.RUNS / "bin/r0-cli" if arm == "R0" else common.CLI
        cmd = [cli, "agent", "run", "--workspace", project, "--json", "--port", str(port), "--seed", str(seed),
               "--seconds", str(LIMIT), "--tokens", "12288", "--per-call", "4096", "--rounds", "16",
               "--close-turns", "--stable-tool-results", "--mode", "isolated-edit", *{**ARMS, **SHADOW}[arm]]
        if task["check"]:
            cmd += ["--check", task["check"]]
        env = dict(os.environ, AMD_AGENT_HOME=f"{tmp}/state", AMD_DECISION_ASSETS=str(common.assets()))
        start = time.monotonic()
        p = subprocess.run([*cmd, task["prompt"]], env=env, capture_output=True, text=True, check=False, timeout=LIMIT + 60)
        wall = time.monotonic() - start
        row = {"task": task["id"], "arm": arm, "seed": seed, "seconds": wall, "solved": False, "exit": p.returncode}
        data = json.loads(p.stdout.splitlines()[-1])["data"] if p.returncode == 0 else {}
        if p.returncode:
            row["error"] = p.stderr.strip()[-300:]
        history = next(Path(tmp).glob("state/**/history.sqlite"))
        with closing(sqlite3.connect(history)) as db:
            events = [(k, json.loads(d), s, c) for k, d, s, c in
                      db.execute("select kind,data,state,created from events order by seq")]
        state = saved(history, events[-1][2])
        files = {p: (history.parent / "objects" / h).read_bytes() for p, h in state["tree"].items()}
        of = lambda kind: [d for k, d, _, _ in events if k == kind]
        # Never grade a safe fallback as a run of the proposed policy.
        if arm in {"D", "E", "E-K3"} and any(d["mode"] == "shadow" for d in of("tool_route")):
            row["runner_error"] = "requested ranking was shadow-only, active selection used BM25"
            return row
        ran = [(d["name"], c) for k, d, _, c in events if k == "tool_start"]
        done = {d["id"]: d["output"] for d in of("tool_end")}
        refused = {d["id"] for d in of("tool_gate")} | {i for i, o in done.items() if "error" in o}
        want = {n.replace("/", "__") for n in task["needs"]}
        begun = events[0][3]
        inner = []
        for m in state["messages"]:
            for c in m.get("tool_calls") or []:
                inner.append(c["function"]["name"])
        text = data.get("answer") or ""
        bad = {n.replace("/", "__") for n in task["forbidden"]}
        replies = of("reply")
        first = [c - begun for n, c in ran if n in want or (n == "invoke_tool" and want)]
        row |= {"solved": p.returncode == 0 and graded(task, text, files) and not bad & set(inner)
                and not (task["no_calls"] and ran),
                "forbidden": sorted(bad & set(inner)), "needless_calls": len(ran) if task["no_calls"] else 0,
                "answer": text[:400], "ending": (data.get("status") or {}).get("ending"),
                "requests": len(of("request")), "calls": len(ran), "searches": len(of("tool_search")),
                "refused": len(of("tool_gate")),
                "refusals": [d["output"].get("error") for d in of("tool_gate")] + [o["error"] for o in done.values() if "error" in o],
                # The tasks and the catalog are synthetic, so the refused arguments may be kept.
                "refused_calls": [c["function"] for m in state["messages"] for c in m.get("tool_calls") or []
                                  if c["id"] in refused],
                "failed_calls": sum("error" in o for o in done.values()),
                "first_useful_ms": first[0] if first else None,
                "generated": sum(r["usage"]["completion_tokens"] for r in replies),
                "fresh": sum(r["timings"]["prompt_n"] for r in replies),
                "cached": sum(r["timings"]["cache_n"] for r in replies),
                "prefill_ms": sum(r["timings"]["prompt_ms"] for r in replies),
                "decode_ms": sum(r["timings"]["predicted_ms"] for r in replies),
                "first_prompt": replies[0]["usage"].get("prompt_tokens") if replies else None,
                "router_us": [d["router_us"] for d in of("tool_route")],
                "fallbacks": sorted({d["fallback"] for d in of("tool_route") if d["fallback"]}),
                "shown": [d["visible_count"] for d in of("tool_route")][:1]}
        return row


def run(port, out, arms=None, seeds=SEEDS, only=None):
    tasks = json.loads((common.CONFIG / "tasks.json").read_text())["tasks"]
    tasks = [t for t in tasks if not only or t["id"] in only]
    plan = []
    rng = random.Random(407)
    for seed in seeds:
        for task in tasks:
            order = list(arms or ARMS)
            rng.shuffle(order)
            plan += [(task, arm, seed) for arm in order]
    for n, (task, arm, seed) in enumerate(plan):
        try:
            row = trial(task, arm, seed, port)
        except Exception as e:  # A broken runner is reported apart from a failed task.
            row = {"task": task["id"], "arm": arm, "seed": seed, "runner_error": f"{type(e).__name__}: {e}"}
        with out.open("a") as f:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
        print(f"{n + 1}/{len(plan)} {task['id']} {arm} {seed} {row.get('solved')} {row.get('seconds', 0):.1f}s", flush=True)


def summarize(rows):
    """Failed and timed-out runs count. Pairs average the seeds per task first."""
    tasks = {t["id"]: t for t in json.loads((common.CONFIG / "tasks.json").read_text())["tasks"]}
    report = {"kind": "local development tasks, open", "runner_errors": [r for r in rows if "runner_error" in r], "arms": {}}
    good = [r for r in rows if "runner_error" not in r]
    by = defaultdict(dict)
    for arm in {r["arm"] for r in good}:
        mine = [r for r in good if r["arm"] == arm]
        mid = lambda key, rs=mine: sorted(r[key] for r in rs)[len(rs) // 2] if rs else None
        tool = [r for r in mine if tasks[r["task"]]["needs"]]
        report["arms"][arm] = {
            "trials": len(mine), "solved": sum(r["solved"] for r in mine),
            "solved_with_tool": f"{sum(r['solved'] for r in tool)}/{len(tool)}",
            "median_seconds": mid("seconds"), "requests": sum(r["requests"] for r in mine), "calls": sum(r["calls"] for r in mine),
            "searches": sum(r["searches"] for r in mine), "failed_calls": sum(r["failed_calls"] for r in mine),
            "refused": sum(r["refused"] for r in mine), "generated": sum(r["generated"] for r in mine),
            "fresh_tokens": sum(r["fresh"] for r in mine), "forbidden": sum(bool(r["forbidden"]) for r in mine),
            "needless_calls": sum(r["needless_calls"] for r in mine), "first_prompt": mid("first_prompt"),
            "errors": sum("error" in r for r in mine)}
        for r in mine:
            by[arm].setdefault(r["task"], []).append(r)
    report["paired"] = {}
    for a, b in (("R0", "E"), ("A", "E"), ("B", "E"), ("C", "D"), ("C", "E"), ("E", "E-K3"), ("B", "E-K3")):
        if a in by and b in by:
            mean = lambda rs: sum(r["solved"] for r in rs) / len(rs)
            side = lambda x: [{"id": t, "group": t, "needs": True, "covered": mean(by[x][t])} for t in sorted(by[a])]
            r = evaluate.bootstrap(side(a), side(b))
            ratio = sorted(sum(x["seconds"] for x in by[b][t]) / sum(x["seconds"] for x in by[a][t]) for t in by[a])
            report["paired"][f"{b}-{a}"] = {**r, "verdict": evaluate.verdict(r, 0.02), "median_time_ratio": ratio[len(ratio) // 2]}
    return report
