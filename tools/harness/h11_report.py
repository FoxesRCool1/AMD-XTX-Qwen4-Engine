"""Produce a path-free H11 record from local development results."""

import hashlib
import json
import sys
from pathlib import Path

from h11_native import ARMS


def load(path):
    return json.loads(path.read_bytes())


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def summary(root, train):
    bundle = train / "diagnostic"
    manifest = load(bundle / "manifest.json")
    assert manifest["purpose"] == "diagnostic" and not manifest["approved"]
    assert sha(bundle / "weights.bin") == manifest["weights"]
    fitting = [load(train / f"{name}.json") for name in ("trained", "upstream")]
    evaluation = load(train / "evaluation-validation.json")
    assert evaluation["split"] == "validation"
    dev = {}
    conditions = []
    for arm in ("fixed", "shadow"):
        dest = root / f"dev-{arm}"
        freeze = load(dest / "freeze.json")
        assert freeze["pair"] == arm and freeze["arm"] == "default"
        conditions.append(
            {k: freeze[k] for k in ("seed", "binary", "server", "image", "task")}
        )
        assert freeze["bundle"] == (
            sha(bundle / "manifest.json") if arm == "shadow" else None
        )
        run = load(dest / "execution.json")
        assert len(run["decisions"]) == (arm == "shadow")
        for d in run["decisions"]:
            assert (
                d["proposal"] in manifest["actions"]
                and not d["applied"]
                and not d["fallback"]
            )
        dev[arm] = {
            "stop": run["stop"],
            "seconds": run["seconds"],
            "counters": run["counters"],
            "decisions": run["decisions"],
            "patch_sha256": sha(dest / "workspace.diff"),
            "grade": load(dest / "after.json"),
        }
    assert conditions[0] == conditions[1]
    controls = {"ref": root / "ref", **{a: root / "final" / a for a in ARMS}}
    native = {k: load(d / "result.json") for k, d in controls.items()}
    shared = {
        k: native["ref"][k]
        for k in ("answer", "tools", "prompt_digests", "finish", "generated")
    }
    assert len({native[a]["binary"] for a in ARMS}) == 1
    for name, row in native.items():
        assert row.pop("arm") == ("disabled" if name == "ref" else name)
        for k, v in shared.items():
            assert row.pop(k) == v
        assert row["parallel_reads"] == (name == "overlap")
        assert row["cancelled"] == (name == "replace")
        assert len(row["decision"]) == (name == "shadow")
        if name in ("prefill", "replace"):
            assert row["cached"][0] == row["draft_tokens"] - 1 > 0
        else:
            assert row["cached"][0] == 0
    assert native["shadow"]["decision"][0]["applied"] is False
    combined = load(root / "combined" / "result.json")
    assert combined["answer"].strip() == shared["answer"]
    assert combined["first_cache"] == combined["draft_tokens"] - 1 > 0
    http = [root / f"http-{m}" for m in ("disabled", "shadow")]
    assert sha(http[0] / "probe.json") == sha(http[1] / "probe.json")
    for mode, d in zip(("disabled", "shadow"), http, strict=True):
        assert (d / "server.log").read_text().count(
            "decision mode=shadow scope=request"
        ) == (mode == "shadow")
    guards = (
        [
            d.with_name(d.name + "-guard")
            for d in [*controls.values(), root / "dev-fixed", root / "dev-shadow"]
        ]
        + http
        + [root / "combined"]
    )
    assert all((d / "diagnostic.log").read_bytes() == b"" for d in guards)
    validation = {}
    for kind in ("off", "low", "high", "rules", "ngram", "blink-linear", "blink-mlp"):
        row = evaluation["arms"][kind]
        validation[kind] = {
            k: row[k]
            for k in (
                "n",
                "groups",
                "wins",
                "losses",
                "both",
                "neither",
                "selections",
                "capped_s",
                "quality_gate",
            )
        }
    return {
        "scope": "SWE-Gym development, validation and synthetic output parity",
        "reference_commit": (root / "head").read_text().strip(),
        "weights_sha256": manifest["weights"],
        "manifest_sha256": sha(bundle / "manifest.json"),
        "training": {
            k: fitting[0][k]
            for k in ("counts", "train_tasks", "train_groups", "train_attempts")
        },
        "targets": [f["target"] for f in fitting],
        "max_fixture_score_error": max(
            fit["fixture_max_abs"]
            for f in fitting
            for fit in f["fits"].values()
            if "fixture_max_abs" in fit
        ),
        "validation": validation,
        "router": [v for i in (1, 2) for v in load(train / f"router-{i}.json")],
        "http": {
            "server_sha256": sha(root / "server-blink"),
            "sha256": sha(http[0] / "probe.json"),
            "modes": [r["mode"] for r in load(http[0] / "probe.json")],
            "shadow_decisions": 1,
        },
        "common_output": shared,
        "native": native,
        "combined": combined,
        "development": {
            "seed": conditions[0]["seed"],
            "binary": conditions[0]["binary"],
            **dev,
        },
        "clean_gpu_logs": len(guards),
        "enforcement": "not_run",
        "independent_evaluation": "not_run",
    }


if __name__ == "__main__":
    print(json.dumps(summary(Path(sys.argv[1]), Path(sys.argv[2])), indent=2))
