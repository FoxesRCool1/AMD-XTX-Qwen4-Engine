"""One persistent Rust router per trial, one pre-tool decision per validation assignment."""

import json
import statistics
import subprocess
import time
import urllib.request
from collections import Counter
from pathlib import Path

import collect
import plan
from common import BIN, checksum, digest, load, write
from evaluate import paired


def throughput(out, data):
    """Freeze measured throughput from train calls. No test outcome enters routing."""
    train = {t["id"] for t in data["tasks"] if t["split"] == "train"}
    calls = []
    for job in data["jobs"]:
        if job["id"] in train and job["arm"] == "high":
            path = out / "jobs" / job["run"] / "execution.json"
            if path.exists():
                calls.extend(load(path)["calls"])

    def rate(k):
        rows = [r for r in calls if r[k + "_ms"] > 0 and r[k + "_n"] >= 32]
        return statistics.median(1000 * r[k + "_n"] / r[k + "_ms"] for r in rows) if rows else None

    return [rate("prompt"), rate("predicted")]


class Policy:
    def __init__(self, out, bundle, mode):
        data = plan.read(out)
        bundle = bundle.resolve(strict=True)
        meta = load(bundle / "manifest.json")
        if mode not in ("enforce", "shadow") or meta["plan"] != load(out / "lock.json"):
            raise ValueError("unrelated bundle or mode")
        if mode == "enforce" and (meta["purpose"] != "candidate" or not meta["approved"]):
            raise ValueError("no approved candidate")
        self.rates = throughput(out, data)
        self.mode = mode
        self.cfg = data["cfg"]
        self.identity = digest([mode, meta, self.rates, checksum(BIN)])
        self.directory = Path("live") / self.identity
        self.cmd = [BIN, "score", self.cfg["assets"], bundle]

    def __enter__(self):
        now = time.monotonic()
        self.process = subprocess.Popen(
            self.cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
        )
        try:
            self.predict({"text": "load check"})
        except BaseException:
            self.process.kill()
            self.process.communicate()
            raise
        self.load_ms = (time.monotonic() - now) * 1000
        return self

    def __exit__(self, *_):
        self.process.communicate(timeout=10)
        if self.process.returncode:
            raise RuntimeError("Rust scorer failed")

    def predict(self, x):
        self.process.stdin.write(json.dumps(x) + "\n")
        self.process.stdin.flush()
        return json.loads(self.process.stdout.readline())

    def __call__(self, statement):
        then = time.monotonic()
        x = collect.initial(statement, self.cfg["limits"])
        mem = collect.telemetry()
        vram = int(Path("/sys/class/drm/card1/device/mem_info_vram_total").read_text()) // 2**20
        with urllib.request.urlopen(self.cfg["engine"] + "/slots", timeout=2) as r:
            busy = sum(s["is_processing"] for s in json.load(r))
        readings = [vram - mem["vram_used_mib"], mem["ram_available_mib"], *self.rates, busy, 1, 0]
        complete = all(v and v > 0 for v in readings[:4]) and not busy
        x["state"][16:] = [*readings, int(complete)]
        start = time.monotonic()
        result = self.predict(x)
        elapsed = (time.monotonic() - start) * 1000
        apply = self.mode == "enforce" and result["eligible"] and elapsed <= 10
        action = result["proposal"] if apply else "high"
        reason = None
        if not apply:
            reason = "shadow" if self.mode == "shadow" else ("deadline" if elapsed > 10 else "abstain")
        return {
            "proposed": result["proposal"],
            "action": action,
            "source": self.mode,
            "fallback": reason,
            "routing_ms": (time.monotonic() - then) * 1000,
            "scoring_ms": elapsed,
            "routing_state": x["state"],
            "router": self.identity,
        }


def compare(out, bundle, mode):
    with Policy(out, bundle, mode) as policy:
        collect.collect(out, resume=True, live=policy)
    rows = []
    proposed = Counter()
    diff_equal = 0
    actions = Counter()
    data = plan.read(out)
    tasks = {t["id"]: t for t in data["tasks"] if t["split"] == "validation"}
    times = []
    for job in data["jobs"]:
        if job["arm"] != "high" or job["id"] not in tasks:
            continue
        base = out / "jobs" / job["run"]
        live = out / policy.directory / job["run"]
        if any(not (p / "after.json").exists() for p in (base, live)):
            continue
        b, c = [load(p / "after.json") for p in (base, live)]
        if not b["valid"] or not c["valid"]:
            continue
        ex = load(live / "execution.json")
        if (
            ex["router"] != policy.identity
            or ex["seed"] != job["seed"]
            or ex["run_id"] != c["run_id"]
            or ex["calls"]
            and ex["calls"][0]["cache_n"]
            or mode == "shadow"
            and ex["action"] != "high"
        ):
            raise ValueError("live join or state mismatch")
        actions[ex["action"]] += 1
        proposed[ex["proposed"]] += 1
        times.append(ex["scoring_ms"])
        rows.append((tasks[job["id"]]["group"], b["success"], c["success"]))
        diff_equal += int(checksum(live / "workspace.diff") == checksum(base / "workspace.diff"))
    report = {
        "mode": mode,
        "paired": paired(rows) if rows else None,
        "load_ms": policy.load_ms,
        "score_ms": times,
        "proposed": dict(proposed),
        "actions": dict(actions),
        "same_patch": diff_equal,
        "planned": sum(j["arm"] == "high" and j["id"] in tasks for j in data["jobs"]),
        "identity": policy.identity,
    }
    write(out / policy.directory / "report.json", report)
    return report
