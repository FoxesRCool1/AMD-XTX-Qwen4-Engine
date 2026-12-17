"""Publish only guarded non-text measurements to the private step 29 directory."""

import json
import sys
from pathlib import Path

import h19
from h00_29_measure import BUILDS, ROOT, verify
from h00_29_report import DATA

FILES = {
    "hot": {"hot": "hot"},
    "quality": {"quality": "C", "edits": "edits"},
    "cpu": {"D": "D"},
    "replay": {"replay": "replay"},
    "pins": {"pins": "pins"},
    "base": {"base": "base"},
    "probe": {"probe": "probe"},
    "decode": {"decode": "decode"},
    "side": {"side": "side"},
    "long": {"long128k": "long128k"},
    "cost": {"cost": "cost"},
    "switch": {"switch": "switch"},
}


def collect(mode):
    source = ROOT / mode
    meta = {"cli": BUILDS["C"], "files": {}}
    if mode != "cpu":
        if (source / "diagnostic.log").read_bytes():
            raise ValueError("kernel diagnostic stop")
        build = (source / "build").read_text().split()[0]
        if mode == "switch":
            if build != h19.digest(Path("target/step26/native")):
                raise ValueError("unexpected native client")
            meta["native"] = build
        else:
            if mode == "hot":
                if build != h19.digest(Path("tools/tool-routing/park0.sh")):
                    raise ValueError("unverified cold guard")
                meta["park0"] = build
                build = h19.digest(ROOT / "server")
            expected_server = BUILDS["server"]
            if mode == "base":
                expected_server = (
                    "3f4a02b03b10e6eadafade9c5c083e37404e9d79b583ecb6e584764f6b46eecd"
                )
                meta["cli"] = (
                    "17aa5fad50d20f7a6481ad370ce32f2c7ae19decae20c5a86e1804a58167c7f3"
                )
            if build != expected_server:
                raise ValueError("worker changed")
            cfg = json.loads((source / "models").read_text())["data"][0]["meta"][
                "engine"
            ]
            expected = (
                [131072, 131072, 2048] if mode == "long" else [262144, 65536, 1024]
            )
            actual = [
                cfg.get(k, False)
                for k in (
                    "seq_ctx",
                    "kv_hot",
                    "prefill_chunk_tokens",
                    "seqs",
                    "spec_depth",
                    "kv",
                    "h20_side",
                )
            ]
            if actual != [
                *expected,
                1,
                2,
                "q8_0",
                mode in ("side", "pins", "cost", "probe", "decode"),
            ]:
                raise ValueError(f"{mode}: wrong configuration {actual}")
            if mode == "hot" and cfg["park"] != 0:
                raise ValueError("parked prefix allowed")
            meta.update(server=build, engine=cfg)
    for old, new in FILES[mode].items():
        src = source / (old + ".jsonl")
        dest = DATA / (new + ".jsonl")
        content = src.read_bytes()
        if not content or not content.endswith(b"\n") or b"/home/" in content:
            raise ValueError(f"{src.name}: incomplete data or local path")
        for line in content.splitlines():
            json.loads(line)
        if dest.exists() and dest.read_bytes() != content:
            raise ValueError("save prior results first")
        dest.write_bytes(content)
        meta["files"][dest.name] = h19.digest(dest)
    (DATA / (mode + "-build.json")).write_text(json.dumps(meta, indent=2) + "\n")


if __name__ == "__main__":
    verify()
    for mode in sys.argv[1:] or FILES:
        collect(mode)
