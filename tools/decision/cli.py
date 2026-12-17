import argparse
from pathlib import Path

import collect
import plan
import workflow
from common import CFG, RUNS, assets, config


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("cmd")
    parser.add_argument("--config", type=Path, default=CFG / "dev.toml")
    parser.add_argument("--plan", type=Path, default=RUNS / "pilot")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--suite", choices=["swe-gym"], default="swe-gym")
    parser.add_argument("--split", default="validation")
    parser.add_argument("--tasks", type=int)
    parser.add_argument("--arms", default="off,low,high")
    parser.add_argument("--seeds", default="11,29")
    parser.add_argument("--seed", type=int)
    parser.add_argument("--resume", action="store_true")
    parser.add_argument("--verify", action="store_true")
    parser.add_argument("--fetch", action="store_true")
    parser.add_argument("--archive", action="store_true")
    parser.add_argument("--threads", type=int, default=1)
    parser.add_argument("--lengths", default="16,64,256")
    parser.add_argument("--models", default="ngram,blink-linear,blink-mlp")
    parser.add_argument("--model", default="blink-linear")
    parser.add_argument("--candidate", action="store_true")
    parser.add_argument("--bundle", type=Path)
    parser.add_argument("--mode", choices=["shadow", "enforce"])
    parser.add_argument("--baseline", choices=["high"], default="high")
    parser.add_argument("--source", type=Path)
    a = parser.parse_args()
    cfg = config(a.config)
    if a.cmd == "doctor":
        print(workflow.doctor(cfg))
    elif a.cmd == "extensions":
        from extras import shadow

        print(shadow(a.plan))
    elif a.cmd == "copy-controls" and a.out:
        from extend import controls

        controls(a.plan, a.out)
    elif a.cmd == "replicate" and a.out and a.seed is not None:
        from replicate import freeze

        print(freeze(a.plan, a.out, a.seed))
    elif a.cmd == "merge-replication" and a.out and a.source:
        from replicate import merge

        print(merge(a.plan, a.source, a.out))
    elif a.cmd == "combine" and a.out and a.source:
        from extend import combine

        print(combine(a.plan, a.source, a.out))
    elif a.cmd == "controls":
        from controls import run

        run(a.plan)
    elif a.cmd == "retry-controls":
        from diagnose import retry

        retry(a.plan)
    elif a.cmd == "regrade":
        from diagnose import regrade

        regrade(a.plan)
    elif a.cmd == "archive":
        from archive import run

        print(run(cfg, a.plan))
    elif a.cmd == "train-upstream":
        from train import train

        print(train(a.plan, a.models.split(","), target="resolved"))
    elif a.cmd == "train":
        from train import train

        print(train(a.plan, a.models.split(",")))
    elif a.cmd == "evaluate":
        from evaluate import evaluate

        print(evaluate(a.plan, a.split))
    elif a.cmd == "export":
        from train import install, trained

        if not a.out or not a.out.resolve().is_relative_to(RUNS.resolve()):
            parser.error("diagnostic export only under runs/decision/")
        if a.candidate:
            from release import candidate

            candidate(a.plan, a.model, a.out, cfg)
            print("candidate", a.out)
            return
        install(trained(a.plan, a.model), a.out, cfg)
        print("diagnostic", a.out)
    elif a.cmd == "bench-router":
        from common import write
        from train import trained

        from bench import bench

        r = bench(
            cfg, a.bundle or trained(a.plan, a.model), a.threads, list(map(int, a.lengths.split(",")))
        )
        write(a.out or RUNS / "bench" / f"{a.model}-{a.threads}.json", r)
        print(r)
    elif a.cmd == "replay" and a.mode == "shadow":
        print(workflow.replay(a.plan, a.bundle, a.split))
    elif a.cmd == "compare-live" and a.mode and a.split == "validation":
        from live_policy import compare

        print(compare(a.plan, a.bundle, a.mode))
    elif a.cmd == "report":
        from analyze import summary

        print(summary(a.plan))
        print(workflow.report(a.plan))
    elif a.cmd == "native":
        from evidence import native

        print(native(a.source, RUNS / "evidence"))
    elif a.cmd == "import-labels":
        from evidence import import_labels

        import_labels(a.source, a.out)
    elif a.cmd == "plan":
        if a.split != "dev":
            parser.error("development only")
        data = plan.freeze(
            cfg, a.out or a.plan, a.tasks or 30, a.arms.split(","), list(map(int, a.seeds.split(",")))
        )
        print(len(data["jobs"]), "jobs")
    elif a.cmd == "assets":
        print(assets(cfg, a.fetch, a.archive))
    elif a.cmd == "images":
        plan.images(a.plan, a.fetch, a.tasks)
    elif a.cmd in ("smoke", "collect"):
        collect.collect(a.plan, (a.tasks or 2) if a.cmd == "smoke" else 0, a.resume)
    elif a.cmd == "audit":
        from audit import audit

        print(audit(a.plan))
    elif a.cmd == "parity":
        from parity import check

        print(check(cfg))
    else:
        parser.error("unknown operation")


if __name__ == "__main__":
    main()
