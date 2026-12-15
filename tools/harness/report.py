"""Export only aggregate technical/development metrics from the fixed local trials."""

import hashlib
import json
import math
import os
import sqlite3
import statistics
from contextlib import closing
from pathlib import Path

root = Path(os.environ.get("AMD_HARNESS_RESULTS", "target/harness-ref"))
pilot = Path("runs/decision/harness")


def load(p):
    return json.loads(p.read_bytes())


def rows(p):
    return [json.loads(line) for line in p.read_text().splitlines()]


def digest(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def demo(folder):
    dest = root / folder
    result = load(dest / "result.json")
    trace = rows(dest / "demo.jsonl")
    result["status_delta"] = {
        k: v - trace[6]["data"]["counters"][k]
        for k, v in trace[7]["data"]["counters"].items()
    }
    db = next(dest.rglob("history.sqlite"))
    with closing(sqlite3.connect(f"file:{db}?mode=ro", uri=True)) as conn:
        visible = sorted(
            v
            for (v,) in conn.execute(
                "select json_extract(data, '$.visible_ms') from events where kind='reply'"
            )
            if v is not None
        )
    result["visible_ms"] = {
        "n": len(visible),
        "p50": statistics.median(visible),
        "p95_nearest_rank": visible[math.ceil(0.95 * len(visible)) - 1],
    }
    return result


def screen(pass_name, pair):
    runs = [rows(root / name / (pass_name + ".jsonl")) for name in pair]
    result = {}
    fields = [
        "prompt",
        "seed",
        "text_hash",
        "prompt_n",
        "predicted_n",
        "finish_reason",
        "cache_n",
        "draft_n",
        "draft_n_accepted",
        "draft_n_short_miss",
    ]
    for run in runs:
        assert len(run) == 17 and run[-1]["rows"] == 15
    a, b = [run[1:-1] for run in runs]
    result["equal"] = sum(
        all(x[k] == y[k] for k in fields) for x, y in zip(a, b, strict=True)
    )
    result["row_digests"] = [
        hashlib.sha256(
            json.dumps([[row[k] for k in fields] for row in seq]).encode()
        ).hexdigest()
        for seq in [a, b]
    ]
    result["max_sampled_vram_mib"] = [
        max(row["gpu"]["vram_used_mib"] for row in r) for r in [a, b]
    ]
    result["max_sampled_gtt_mib"] = [
        max(row["gpu"]["gtt_used_mib"] for row in r) for r in [a, b]
    ]
    for prompt in ["copy", "long", "reason"]:
        result[prompt] = {
            m: [
                statistics.median(x[m] for x in r if x["prompt"] == prompt)
                for r in [a, b]
            ]
            for m in ["tok_s", "ttft_ms", "prompt_tps"]
        }
    return result


def control(plan):
    task = next(t for t in plan["tasks"] if t["split"] == "train")
    assert task["hash"] == load(root / "dev/freeze.json")["task"]
    job = next(
        j
        for j in plan["jobs"]
        if j["id"] == task["id"] and j["arm"] == "high" and j["seed"] == 11
    )
    folder = pilot / "jobs" / job["run"]
    after = load(folder / "after.json")
    e = load(folder / "execution.json")
    return {
        "seconds": e["wall_s"],
        "tools": len(e["tools"]),
        "calls": len(e["calls"]),
        "generated": e["generated"],
        "build": e["build"],
        "diff_bytes": (folder / "workspace.diff").stat().st_size,
        "grade": {
            k: after[k]
            for k in [
                "valid",
                "resolved",
                "regressions",
                "tests",
                "grader",
                "grading_s",
            ]
        },
    }


def main():
    data = {"schema": 1, "scope": "development", "blind": "not_run"}
    data["constrained"] = load(root / "constrained.json")
    small = load(root / "small-config")
    data["config_only"] = {
        k: small[k]
        for k in [
            "kv",
            "seqs",
            "seq_ctx",
            "kv_hot",
            "host_expert_layers",
            "park_budget_bytes",
            "host_cache_budget_bytes",
        ]
    }
    data["cpu_checks"] = {}
    for label in ["workspace-test", "workspace-final", "opt-tests-current"]:
        results = [
            line.split()
            for line in (root / label).read_text().splitlines()
            if line.startswith("test result:")
        ]
        assert results and all(r[2] == "ok." for r in results)
        data["cpu_checks"][label] = {
            name: sum(int(r[col]) for r in results)
            for name, col in [("passed", 3), ("failed", 5), ("ignored", 7)]
        }
    data["sha256"] = {
        f: digest(root / f)
        for f in ["amd-engine-server", "candidate", "h04", "cli-new", "source.sha256"]
    }
    data["sha256"]["plan"] = digest(pilot / "plan.json")
    data["sha256"]["diagnostic"] = digest(pilot / "diagnostic/manifest.json")
    data["sha256"].update(
        {k: v for k, v in load(root / "tokenizer.json").items() if k.endswith("sha256")}
    )
    cfg = load(root / "xtx/models")["data"][0]["meta"]["engine"]
    data["config"] = {
        k: cfg[k]
        for k in [
            "profile",
            "ngram",
            "mtp_block",
            "kv",
            "seqs",
            "seq_ctx",
            "kv_hot",
            "spec_depth",
            "park",
            "park_budget_bytes",
            "host_cache_budget_bytes",
            "sampling",
        ]
    }
    env = rows(root / "xtx/cold.jsonl")[0]
    plan = load(pilot / "plan.json")
    data["manifest"] = {
        "git": env["git"],
        "kernel": env["system"]["kernel"],
        "packages": env["system"]["packages"],
        "cpu": "Ryzen 9 7950X",
        "ram_gib": 61,
        "gpu": "RX 7900 XTX 24 GiB",
        "power": "high",
        "benchmark_sha256": (root / "xtx/build").read_text().splitlines()[1].split()[0],
        "agent_limits": plan["cfg"]["limits"],
        "effort": "high",
        "seed": 11,
        "screen": {k: env["run"][k] for k in ["prompts", "seeds", "sampling", "n"]},
    }
    for label, pair in [
        ("server", ["xtx", "xtx-new"]),
        ("repeat", ["xtx-repeat", "xtx-final"]),
        ("confirmation", ["xtx-repeat", "xtx-confirm"]),
    ]:
        data[label] = {key: screen(key, pair) for key in ["cold", "warm"]}
        data[label]["probe_match"] = digest(root / pair[0] / "probe.json") == digest(
            root / pair[1] / "probe.json"
        )
        data[label]["builds"] = [
            (root / d / "build").read_text().split()[0] for d in pair
        ]
    data["windows"] = []
    a, b = [rows(root / f"{k}-long/window.jsonl") for k in ["http", "native"]]
    if len(a) != 16:
        raise ValueError("incomplete series")
    for x, y in zip(a, b, strict=True):
        assert (x["label"], x["target"]) == (y["label"], y["target"])
        data["windows"].append(
            {
                "target": x["target"],
                "case": x["label"],
                "prompt_match": x["prompt"] == y["prompt"],
                "answer_match": x["answer"] == y["answer"],
                "both_correct": x["correct"] and y["correct"],
                "input": x["usage"]["prompt_tokens"],
                "new": [z["timings"]["prompt_n"] for z in [x, y]],
                "seconds": [z["seconds"] for z in [x, y]],
                "visible_ms": [z["visible_ms"] for z in [x, y]],
                "retained": [
                    [
                        e["retained"]
                        for e in z["timings"]["cache_events"]
                        if e["kind"] == "restore"
                    ]
                    for z in [x, y]
                ],
            }
        )
    data["roles"] = []
    for name in [
        "roles-run",
        "roles-swarm",
        "roles-swarm2",
        "again-swarm",
        "again-swarm2",
        "final-swarm",
        "final-swarm2",
        "budget-swarm",
        "budget-swarm2",
    ]:
        directory = root / name
        role = load(directory / "summary.json")
        role["trial"] = name
        role["binary"] = (directory / "build").read_text().split()[0]
        if role["stop"] == "rejected":
            with closing(
                sqlite3.connect(
                    f"file:{next(directory.rglob('history.sqlite'))}?mode=ro", uri=True
                )
            ) as db:
                row = db.execute(
                    "select data from events where kind='rejected' order by seq desc limit 1"
                ).fetchone()
                role["rejection"] = json.loads(row[0])["reason"]
        data["roles"].append(role)
    data["roles"][0]["checks"] = [
        load(root / "roles-run/answer.json")["data"]["status"]["check"]["passed"]
    ]
    data["development"] = {"pilot_python": control(plan)}
    data["embedding"] = load(root / "embedding.json")
    data["shadow"] = load(root / "shadow/result.json")
    for folder in ["http-demo3", "native-demo3", "http-demo4", "native-demo4"]:
        data[folder] = demo(folder)
    data["vision3"] = load(root / "vision3/result.json")
    for folder in [
        "demo-server3",
        "demo-local3",
        "demo-server4",
        "demo-local4",
        "vision3",
    ]:
        data["sha256"][folder] = (root / folder / "build").read_text().split()[0]
    for case in ["dev", "dev-c", "dev-d", "dev-fixed", "dev-shadow"]:
        folder = root / case
        if not (folder / "after.json").exists():
            data["development"][case] = {"status": "incomplete"}
            continue
        execution = load(folder / "execution.json")
        freeze = load(folder / "freeze.json")
        data["development"][case] = {
            "freeze": {k: v for k, v in freeze.items() if k != "image"},
            "image_digest": freeze["image"].split("@")[-1],
            "diff_bytes": (folder / "workspace.diff").stat().st_size,
            "failed_tools": sum(
                (t[1] if isinstance(t, list) else t["exit"]) != 0
                for t in execution["tools"]
            ),
            "exit": execution["exit"],
            "seconds": execution["seconds"],
            "decisions": execution.get("decisions", []),
            "stop": execution.get("stop"),
            "tools": len(execution["tools"]),
            "counters": execution["counters"],
            "grade": load(folder / "after.json"),
        }
    fixed, shadow = [data["development"][f"dev-{name}"] for name in ["fixed", "shadow"]]
    if "freeze" in fixed and "freeze" in shadow:
        for key in ["task", "binary", "arm", "seed", "server"]:
            assert fixed["freeze"][key] == shadow["freeze"][key]
        assert fixed["image_digest"] == shadow["image_digest"]
        assert shadow["freeze"]["bundle"] == data["sha256"]["diagnostic"]
        data["pair_comparison"] = {
            "patch_match": digest(root / "dev-fixed/workspace.diff")
            == digest(root / "dev-shadow/workspace.diff"),
            "one_shadow_proposal": fixed["decisions"] == []
            and len(shadow["decisions"]) == 1
            and shadow["decisions"][0]["applied"] is False
            and shadow["decisions"][0]["proposal"] is not None,
        }
    t = load(pilot / "trained.json")
    data["training"] = {
        k: t[k]
        for k in ["counts", "train_attempts", "train_groups", "train_tasks", "target"]
    }
    data["validation"] = {
        k: {
            m: v[m]
            for m in [
                "n",
                "groups",
                "wins",
                "losses",
                "both",
                "neither",
                "difference",
                "interval",
                "capped_s",
            ]
        }
        for k, v in load(pilot / "evaluation-validation.json")["arms"].items()
        if k in ["high", "off", "low", "ngram", "blink-linear", "blink-mlp"]
    }
    data["router"] = {n: load(pilot / f"router-{n}.json") for n in [1, 2]}
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
