"""One-way local gate. Diagnostic snapshots cannot silently become release candidates."""

import tempfile
from pathlib import Path

from common import load, write
from evaluate import evaluate
from train import install, trained


def candidate(out, kind, dest, cfg):
    if kind not in ("ngram", "blink-linear", "blink-mlp"):
        raise ValueError("unsupported candidate")
    reports = [evaluate(out, split) for split in ("calibration", "validation")]
    for report in reports:
        if report["counts"]["pending"] or report["counts"]["invalid"]:
            raise ValueError("incomplete evidence")
        if not report["arms"].get(kind, {}).get("quality_gate"):
            raise ValueError("quality gate inconclusive")
    allowed = [
        action for action in ("off", "low") if all(r["arms"][action]["quality_gate"] for r in reports)
    ]
    if not allowed:
        raise ValueError("no individually qualified actions")
    source = trained(out, kind)
    manifest = load(source / "manifest.json")
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        write(base / "manifest.json", manifest | {"approved": allowed, "purpose": "candidate"})
        write(base / "weights.bin", (source / "weights.bin").read_bytes())
        install(base, dest, cfg)
