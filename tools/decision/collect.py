"""Development only. Checkpoints separate the observation, execution and grader."""

import json
import os
import subprocess
import time
import urllib.request
from pathlib import Path

import agent
import plan
from adapters import gym
from common import BIN, CFG, PINS, checksum, digest, load, problems, write


def encode(cfg, inputs, kind="blink", bundle=None):
    cmd = [BIN, kind, cfg["assets"]]
    if bundle:
        cmd.append(bundle)
    proc = subprocess.run(
        cmd,
        input="".join(json.dumps(x) + "\n" for x in inputs),
        capture_output=True,
        text=True,
        check=True,
    )
    records = [json.loads(line) for line in proc.stdout.splitlines()]
    if len(records) != len(inputs):
        raise ValueError("missing vectors")
    return records


def initial(statement, limits):
    state = (
        [1, 0, 0, 0, None, 0, 0, 0, None, 0, 0, 0, 0, None, None, limits["seconds"] * 1000]
        + [None] * 7
        + [0]
    )
    return {"text": statement, "state": state}


def validate_controls(out, task, image):
    path = out / "controls" / (task["instance_id"] + ".json")
    retry = out / "retries" / path.name
    if retry.exists():
        pair = load(retry)
        if not isinstance(pair, list):
            return False
    elif path.exists():
        pair = load(path)
    elif path.with_suffix(".error").exists():
        return False
    else:
        pair = gym.controls(task, image)
        write(path, pair)
    neg, pos = pair
    return neg["valid"] and pos["valid"] and not neg["resolved"] and pos["resolved"]


def prepare(out, data):
    cfg = data["cfg"]
    bank = problems(cfg)
    vectors = {}
    for kind in ("blink", "ngram"):
        inputs = [initial(bank[t["id"]]["problem_statement"], cfg["limits"]) for t in data["tasks"]]
        vectors[kind] = encode(cfg, inputs, kind)
    for k, t in enumerate(data["tasks"]):
        if digest(bank[t["id"]]) != t["hash"]:
            raise ValueError("changed statement")
        path = out / "features" / (t["hash"] + ".json")
        record = {kind: vs[k] for kind, vs in vectors.items()}
        if path.exists() and load(path) != record:
            raise ValueError("different exporter")
        write(path, record)


def telemetry():
    ram = next(
        int(r.split()[1]) // 1024
        for r in Path("/proc/meminfo").read_text().splitlines()
        if r.startswith("MemAvailable:")
    )
    gpu = Path("/sys/class/drm/card1/device")
    return {
        "ram_available_mib": ram,
        "vram_used_mib": int((gpu / "mem_info_vram_used").read_text()) // 2**20,
        "gtt_used_mib": int((gpu / "mem_info_gtt_used").read_text()) // 2**20,
    }


def collect(out, smoke=0, resume=False, live=None):
    data = plan.read(out)
    cfg = data["cfg"]
    url = cfg["engine"]
    if url != "http://127.0.0.1:18971":
        raise RuntimeError("only a dedicated local test server")
    from audit import audit

    audit(out)
    prepare(out, data)
    tasks = {t["id"]: t for t in data["tasks"]}
    bank = problems(cfg, grader=True)
    images = load(out / "images.json")
    pinned = load(CFG / "images.json")
    if any(images[i] != pinned[i] for i in tasks):
        raise ValueError("unapproved image")
    jobs = data["jobs"]
    if smoke:
        subset = [i for i, t in tasks.items() if t["split"] == "train"][:smoke]
        jobs = [
            j
            for j in jobs
            if j["seed"] == data["seeds"][0] and j["arm"] in ("off", "high") and j["id"] in subset
        ]
    if live:
        jobs = [j for j in jobs if tasks[j["id"]]["split"] == "validation" and j["arm"] == "high"]
    with urllib.request.urlopen(url + "/v1/models", timeout=10) as r:
        engine = json.load(r)["data"][0]["meta"]["engine"]
    model = engine["ngram"]["primary_sha256"]
    if model != "9ac1d6d207656af457571f7acd06896f0af1a71c40cd14ea1c99d2c1d2bd1832":
        raise RuntimeError("model mismatch")
    build = checksum(Path(os.environ["DECISION_SERVER"]))
    route = live.directory if live else "jobs"
    for job in jobs:
        i, arm, run = job["id"], job["arm"], job["run"]
        d = out / route / run
        if live:
            run = digest([run, live.identity])[:32]
        result = d / "after.json"
        if (d / "submission.error").exists():
            print("blocked: extraction", run, flush=True)
            continue
        if (d / "before.json").exists() and not (d / "workspace.diff").exists():
            print("blocked: interrupted before patch checkpoint", run, flush=True)
            continue
        if (d / "grader.error").exists() and not result.exists():
            print("blocked: use regrade", run, flush=True)
            continue
        if result.exists():
            if not resume:
                raise ValueError("use --resume")
            continue
        task = bank[i]
        image = images[i]["image"]
        if subprocess.run(
            ["docker", "image", "inspect", image], capture_output=True, check=False
        ).returncode:
            print("blocked: image", i, flush=True)
            continue
        diag = subprocess.check_output(
            ["journalctl", "-k", "--since", "@" + os.environ["DECISION_START"], "--no-pager"]
        ).lower()
        if b"gpu reset" in diag or b"ring " in diag and (b"timeout" in diag or b"timedout" in diag):
            raise RuntimeError("GPU diagnostic stop")
        print("starting", i, arm, job["seed"], flush=True)
        try:
            valid = validate_controls(out, task, image)
        except (subprocess.SubprocessError, RuntimeError) as e:
            write(out / "controls" / (i + ".error"), {"error": type(e).__name__})
            valid = False
        if not valid:
            print("blocked: environment controls", i, flush=True)
            continue
        before = load(out / "features" / (tasks[i]["hash"] + ".json"))
        if not (d / "execution.json").exists():
            if telemetry()["ram_available_mib"] < 10000:
                raise RuntimeError("low RAM")
            with agent.post(url, "unload", {}, 120) as r:
                if not json.load(r)["ok"]:
                    raise RuntimeError("session reset failed")
            with gym.sandbox(
                image, task["base_commit"], lifetime=1200 if cfg["limits"]["seconds"] > 500 else 600
            ) as execute:
                pre = {
                    "schema_version": 1,
                    "opaque_run_id": run,
                    "turn_id": 1,
                    "phase": "initial",
                    "encoder_sha256": PINS["model.safetensors"]["sha256"],
                    "feature_schema_sha256": checksum(CFG / "features.json"),
                    "features": before,
                    "allowed_actions": data["arms"],
                    "budget_before": cfg["limits"],
                    "monotonic_timestamp": time.monotonic(),
                }
                write(d / "before.json", pre)
                start = time.monotonic()
                decision = live(task["problem_statement"]) if live else {}
                arm = decision.get("action", arm)
                limits = cfg["limits"]
                if live:
                    limits = limits | {"seconds": limits["seconds"] - (time.monotonic() - start)}
                cpu = time.process_time()
                execution = agent.solve(
                    task["problem_statement"],
                    arm,
                    job["seed"],
                    limits,
                    url,
                    lambda *args: gym.tool(execute, *args),
                )
                execution.update(
                    schema_version=1,
                    run_id=run,
                    proposed=arm,
                    action=arm,
                    source="router" if live else "fixed",
                    fallback=None,
                    seed=job["seed"],
                    model=model,
                    build=build,
                    cpu_s=time.process_time() - cpu,
                    memory=telemetry(),
                    image=image,
                    wall_s=time.monotonic() - start,
                )
                execution.update(decision)
                write(d / "execution.json", execution)
                try:
                    diff = gym.patch(execute)
                except (ValueError, subprocess.SubprocessError) as e:
                    write(
                        d / "submission.error",
                        {
                            "stage": "patch",
                            "error": type(e).__name__,
                            "exit": getattr(e, "returncode", None),
                            "run_id": run,
                        },
                    )
                    print("blocked: extraction", run, type(e).__name__, flush=True)
                    continue
                write(d / "workspace.diff", diff)
        execution = load(d / "execution.json")
        diff = (d / "workspace.diff").read_bytes()
        try:
            label = gym.grade(task, image, diff)
        except (subprocess.SubprocessError, RuntimeError) as e:
            write(d / "grader.error", {"error": type(e).__name__})
            continue
        label["grading_s"] = label.pop("seconds", None)
        label.update(
            schema_version=1,
            run_id=run,
            reward=int(label["resolved"]),
            timeout=execution["stop"] == "timeout",
            seconds=execution["wall_s"],
            success=bool(diff) and label["resolved"] and execution["stop"] == "complete",
        )
        write(result, label)
        print(
            "finished",
            i,
            arm,
            execution["stop"],
            execution["generated"],
            len(execution["tools"]),
            len(diff),
            label,
            flush=True,
        )
