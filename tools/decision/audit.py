"""Recompute the allowlisted pre-state. Labels are only inspected after equality checks."""

import itertools

import plan
from collect import encode, initial
from common import CFG, GYM, PINS, checksum, digest, load, problems, write


def expected_grid(data):
    seeds = data["seeds"]
    tasks = [t["id"] for t in data["tasks"]]
    if "parent" in data and any(t["split"] != "train" for t in data["tasks"]):
        raise ValueError("replication contains held-out tasks")
    if "replication" not in data:
        return set(itertools.product(tasks, data["arms"], seeds))
    # Rebuild the exact original grid and appended training blocks. The
    # last seed must never create pending or eligible validation jobs.
    n = len(tasks) * len(data["arms"]) * (len(seeds) - 1)
    base = dict(data, seeds=seeds[:-1], jobs=data["jobs"][:n])
    del base["replication"]
    extra = plan.replication_blocks(base, seeds[-1])
    if digest(extra) != data["replication"] or data["jobs"][n:] != extra["jobs"]:
        raise ValueError("training replication changed")
    return expected_grid(base) | expected_grid(extra)


def audit(out, require_all=False):
    data = plan.read(out)
    tasks = {t["id"]: t for t in data["tasks"]}
    if len(tasks) != len(data["tasks"]):
        raise ValueError("duplicate task")
    bank = problems(data["cfg"])
    groups = {}
    for i, t in tasks.items():
        if digest(bank[i]) != t["hash"] or bank[i]["repo"] != t["group"]:
            raise ValueError("development source changed")
        if groups.setdefault(t["group"].lower(), t["split"]) != t["split"]:
            raise ValueError("repository leak")
    jobs = data["jobs"]
    expected = expected_grid(data)
    if (
        {(j["id"], j["arm"], j["seed"]) for j in jobs} != expected
        or len(jobs) != len(expected)
        or len({j["run"] for j in jobs}) != len(jobs)
    ):
        raise ValueError("duplicate or incomplete job grid")
    inputs = [initial(bank[i]["problem_statement"], data["cfg"]["limits"]) for i in tasks]
    schema = checksum(CFG / "features.json")
    index = {
        t["hash"]: digest([PINS["model.safetensors"], PINS["tokenizer.json"], schema, digest(x)])
        for t, x in zip(tasks.values(), inputs, strict=True)
    }
    identity = out / "feature-identity.json"
    if identity.exists() and load(identity) != index:
        raise ValueError("feature identity changed")
    for kind in ("blink", "ngram"):
        # Swap order and metadata, varying future outcomes. Only pre-state can cross the Rust boundary.
        other = [{"state": x["state"], "text": x["text"]} for x in inputs[::-1]]
        a = encode(data["cfg"], inputs, kind)
        b = encode(data["cfg"], other, kind)
        if a != b[::-1]:
            raise ValueError("order dependence")
        for t, x in zip(tasks.values(), a, strict=True):
            f = out / "features" / (t["hash"] + ".json")
            if f.exists() and x != load(f)[kind]:
                raise ValueError("mismatched features")
    counts = {"jobs": len(jobs), "valid": 0, "invalid": 0, "pending": 0}
    pins = load(CFG / "images.json")
    builds = set()
    for job in jobs:
        if job["run"] != digest([data["cfg"], job["id"], job["seed"], job["arm"]])[:32]:
            raise ValueError("incorrect opaque ID")
        d = out / "jobs" / job["run"]
        if not (d / "after.json").exists():
            counts["pending"] += 1
            continue
        pre, exe, res = [load(d / (s + ".json")) for s in ("before", "execution", "after")]
        frozen = load(out / "features" / (tasks[job["id"]]["hash"] + ".json"))
        if (
            pre["features"] != frozen
            or set(pre)
            != {
                "schema_version",
                "opaque_run_id",
                "turn_id",
                "phase",
                "encoder_sha256",
                "feature_schema_sha256",
                "features",
                "allowed_actions",
                "budget_before",
                "monotonic_timestamp",
            }
            or set(frozen) != {"blink", "ngram"}
            or pre["phase"] != "initial"
            or pre["turn_id"] != 1
            or pre["budget_before"] != data["cfg"]["limits"]
            or job["arm"] not in pre["allowed_actions"]
            or any(r["schema_version"] != 1 for r in (pre, exe, res))
            or pre["feature_schema_sha256"] != checksum(CFG / "features.json")
            or pre["encoder_sha256"] != PINS["model.safetensors"]["sha256"]
        ):
            raise ValueError("prestate changed")
        if (
            not pre["opaque_run_id"] == exe["run_id"] == res["run_id"] == job["run"]
            or exe["image"] != pins[job["id"]]["image"]
            or res["grader"] != GYM
            or exe["seed"] != job["seed"]
            or exe["action"] != job["arm"]
        ):
            raise ValueError("incorrect join")
        if (
            exe["generated"] > data["cfg"]["limits"]["generated"]
            or exe["generated"] != sum(c["predicted_n"] for c in exe["calls"])
            or any(c["predicted_n"] > data["cfg"]["limits"]["call"] for c in exe["calls"])
            or exe["calls"]
            and exe["calls"][0]["cache_n"]
        ):
            raise ValueError("budget or prefix violation")
        builds.add((exe["model"], exe["build"]))
        counts["valid" if res["valid"] else "invalid"] += 1
    if len(builds) > 1:
        raise ValueError("different builds in a fixed arm comparison")
    if not identity.exists():
        write(identity, index)
    if require_all and counts["valid"] != len(jobs):
        raise ValueError("incomplete observations")
    return counts
