"""One entry point. Every command works offline. Card stages are separate (card.sh)."""

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

import common
import report

HERE = Path(__file__).parent
DEV = {"dev": "train+calibration", "train": "train", "calibration": "calibration", "validation": "validation"}
# Which automated tests prove which ID. `card` and `outside` need more than this machine's CPU.
PROOF = {"T01": ["test_t01"], "T02": ["test_t02"], "T03": ["test_t03"], "T04": ["test_t04", "test_killed"],
         "T05": ["test_t05"], "T06": ["test_t06"], "T07": ["test_t07"], "T08": ["test_t08"], "T09": ["test_t09"],
         "T10": ["test_t10"], "T11": ["test_http", "test_stdio"], "T12": ["test_t12"], "T13": ["test_t13"],
         "T14": "encoder.json", "T15": ["test_t15"], "T16": "cache-live.json", "T17": ["test_t15_t17"], "T18": None,
         "T19": ["test_t19"], "T20": "parity.json", "T21": ["test_t21"], "T22": ["test_t22"], "T23": ["test_t23"],
         "T24": ["test_t24"]}


def python():
    """The development environment with numpy and scikit-learn, from this tree or the main one."""
    if path := common.assets():
        candidate = path.parents[2] / "target/decision-env/bin/python"
        if candidate.is_file():
            return candidate
    return None


def need_python():
    """Run this command again there. Training and Model2Vec need packages the system lacks."""
    path = python()
    if path and Path(sys.prefix) != path.parents[1]:
        os.execv(path, [path, "-B", *sys.argv])


def doctor(_):
    data = {"offline": True, "cli": common.CLI.is_file(), "ranker": common.BIN.is_file(),
            "encoder_assets": common.assets() is not None, "training_python": python() is not None,
            "reference_client": (common.RUNS / "bin/r0-cli").is_file(), "bubblewrap": Path("/usr/bin/bwrap").is_file(),
            "bundle": (common.RUNS / "bundle/bundle.json").is_file(),
            "bfcl_package": (common.RUNS / "external/bfcl/w.whl").is_file()}
    try:
        common.verify()
        data["splits"] = "verified"
    except (ValueError, OSError) as e:
        data["splits"] = str(e)
    print(json.dumps(data, indent=1))
    return 0 if data["cli"] and data["ranker"] and data["splits"] == "verified" else 1


def test(args):
    """Runs the suite and records one status per test ID."""
    import unittest

    sys.path.insert(0, str(HERE / "tests"))
    pattern = {"cpu": "test_[adn]*.py", "mcp-local": "test_mcp.py", "all": "test_*.py"}[args.suite]
    if (ref := common.RUNS / "bin/r0-cli").is_file():
        os.environ.setdefault("R0_CLI", str(ref))
    seen = {}

    class Result(unittest.TextTestResult):
        def addSuccess(self, t):
            seen.setdefault(t.id().split(".")[-1], "PASS")
            super().addSuccess(t)

        def addSkip(self, t, reason):
            seen[t.id().split(".")[-1]] = "BLOCKED"
            super().addSkip(t, reason)

        def addSubTest(self, t, sub, err):
            if err:
                seen[t.id().split(".")[-1]] = "FAIL"
            super().addSubTest(t, sub, err)

        def addFailure(self, t, err):
            seen[t.id().split(".")[-1]] = "FAIL"
            super().addFailure(t, err)

        def addError(self, t, err):
            seen[t.id().split(".")[-1]] = "FAIL"
            super().addError(t, err)

    suite = unittest.defaultTestLoader.discover(str(HERE / "tests"), pattern)
    ok = unittest.TextTestRunner(resultclass=Result).run(suite).wasSuccessful()
    common.RUNS.mkdir(parents=True, exist_ok=True)
    path = common.RUNS / "tests.json"
    saved = json.loads(path.read_text()) if path.is_file() else {}
    path.write_text(json.dumps({**saved, **seen}, indent=1, sort_keys=True))
    return 0 if ok else 1


def status():
    tests = report.load("tests.json") or {}
    out = {}
    for key, proof in PROOF.items():
        if proof is None:
            state = "UNTESTED"
        elif isinstance(proof, str):
            # TR10 repeats the full same-options control, including K0.
            data = report.load("tr10.json") if key == "T20" else None
            if data is None:
                data = report.load(proof)
            state = "UNTESTED" if data is None else {"passed": "PASS", "failed": "FAIL"}.get(data.get("status"), "UNTESTED")
        else:
            states = [v for k, v in tests.items() if any(k.startswith(p) for p in proof)]
            state = next((s for s in ("FAIL", "BLOCKED") if s in states), "PASS" if states else "UNTESTED")
        out[key] = {"case": report.IDS[key], "status": state}
    return out


def index(args):
    cmd = [common.BIN, "bench", common.CATALOG, "--sizes", args.sizes, "--mode", args.mode]
    if args.mode != "bm25":
        cmd += ["--assets", common.assets()]
    return subprocess.run(cmd, check=False).returncode


def compare(args):
    import evaluate

    if args.stage == "agent":
        raise SystemExit("the agent stage needs the card: tools/tool-routing/card.sh OUT trials")
    bundle = common.RUNS / "bundle"
    data = evaluate.compare(DEV[args.split], args.arms.split(","), bundle if (bundle / "bundle.json").is_file() else None)
    common.RUNS.mkdir(parents=True, exist_ok=True)
    (common.RUNS / f"retrieval-{args.split}.json").write_text(json.dumps(data, indent=1))
    for arm, depths in data["arms"].items():
        for k, r in depths.items():
            if isinstance(r, dict) and k in ("5", "8", "all"):
                print(arm, k, f"covered {r['covered']:.3f}", f"tokens {r['tokens']:.0f}")
    for name, r in data["paired"].items():
        print(name, f"{r['difference']:+.3f}", r["ci95"], r["verdict"])
    return 0


def train(args):
    need_python()
    import train as trainer

    data = trainer.train([int(s) for s in args.seeds.split(",")], common.RUNS / "bundle")
    print(json.dumps({k: v for k, v in data.items() if k != "runs"}, indent=1))
    return 0


def replay(args):
    """Would the observed variant have shown something else? No claim about time or success."""
    rows = [r for r in common.verify() if r["split"] in DEV[args.split].split("+")]
    bundle = common.RUNS / "bundle"
    active, seen = common.rank(rows, "bm25"), common.rank(rows, "adaptive", bundle=bundle)
    same = sum(a["selection"]["ids"] == b["selection"]["ids"] for a, b in zip(active, seen, strict=True))
    print(json.dumps({"mode": args.mode, "active": "C", "candidate": "F", "requests": len(rows), "same_selection": same,
                      "candidate_fallbacks": sum(b["used"] != "adaptive" for b in seen)}))
    return 0


def caches(args):
    import cache

    data = cache.cpu(args.strategies.split(","), [int(c) for c in args.contexts.split(",")], common.RUNS / "cache")
    data["changes"] = cache.changes(json.loads((common.RUNS / "cache" / f"K2-{args.contexts.split(',')[0]}.json").read_text())[2])
    (common.RUNS / "cache-cpu.json").write_text(json.dumps(data, indent=1))
    return 0


def freeze(args):
    """Everything a blind run depends on. The operator draws tasks only after this exists."""
    git = lambda *a: subprocess.run(["git", *a], cwd=common.REPO, capture_output=True, text=True, check=True).stdout.strip()
    if git("status", "--porcelain"):
        raise SystemExit("commit first, a freeze needs a clean tree")
    files = [common.CLI, common.BIN, *sorted(common.CONFIG.iterdir()), *sorted(HERE.glob("*.py")), HERE / "card.sh"]
    if (common.RUNS / "bundle/bundle.json").is_file():
        files.append(common.RUNS / "bundle/bundle.json")
    data = {"version": 1, "commit": git("rev-parse", "HEAD"), "files": {p.name: common.sha(p) for p in files},
            "primary_metric": "solved on first attempt", "reference_arm": "C", "candidate_arm": "E",
            "margin": -0.02, "bootstrap": {"draws": 10000, "seed": 407, "unit": "task family or repository"},
            "limits": {"seconds": 120, "tokens": 12288, "per_call": 4096, "rounds": 16},
            "isolation_required": list(report.ISOLATION)}
    data["freeze"] = common.sha(data)
    args.out.mkdir(parents=True, exist_ok=False)
    (args.out / "manifest.json").write_text(json.dumps(data, indent=1))
    print(data["freeze"])
    return 0


def blind(args):
    """Import the operator's aggregate. It carries the label its recorded isolation allows."""
    data = json.loads(args.aggregate.read_text())
    frozen = json.loads((args.freeze / "manifest.json").read_text())
    if data.get("freeze") != frozen["freeze"]:
        raise SystemExit("this aggregate belongs to another freeze")
    if any(k in data for k in ("tasks", "trials", "answers")):
        raise SystemExit("only aggregated values may come back from a holdout")
    data["label"] = report.blindness(data.get("isolation", {}))
    (common.RUNS / "holdout.json").write_text(json.dumps(data, indent=1))
    print(data["label"])
    return 0


def summary(_):
    states = status()
    (common.RUNS / "status.json").write_text(json.dumps(states, indent=1))
    for key, row in states.items():
        print(key, row["status"], row["case"])
    print(report.write(), "rows in summary.csv")
    report.export()
    return 1 if any(r["status"] == "FAIL" for r in states.values()) else 0


def main():
    p = argparse.ArgumentParser(prog="tools/tool-routing/run", description=__doc__)
    sub = p.add_subparsers(dest="command", required=True)

    def add(name, call, **options):
        s = sub.add_parser(name)
        s.set_defaults(call=call)
        for key, kw in options.items():
            s.add_argument("--" + key, **kw)
        return s

    add("doctor", doctor, offline={"action": "store_true"})
    add("test", test, suite={"choices": ["cpu", "mcp-local", "all"], "default": "cpu"})
    add("index", index, catalog={"default": "fixtures"}, sizes={"default": "10,100,1000,10000"}, mode={"default": "hybrid"})
    add("compare", compare, split={"choices": list(DEV), "default": "dev"}, stage={"choices": ["retrieval", "agent"], "default": "retrieval"},
        arms={"default": "B,C,D,E"})
    add("train", train, split={"choices": ["train"], "default": "train"}, calibration={"choices": ["calibration"], "default": "calibration"},
        seeds={"default": "11,29,47"})
    add("replay", replay, mode={"choices": ["shadow"], "default": "shadow"}, split={"choices": list(DEV), "default": "validation"})
    add("cache", caches, strategies={"default": "K0,K1,K2,K3,K2+K3"}, contexts={"default": "4096,32768,128000"})
    add("freeze", freeze, out={"type": Path, "required": True})
    add("blind-import", blind, aggregate={"type": Path, "required": True}, freeze={"type": Path, "required": True})
    add("report", summary, input={"default": "runs/tool-routing"})
    args = p.parse_args()
    raise SystemExit(args.call(args))


if __name__ == "__main__":
    main()
