#!/usr/bin/env python3
"""Runs the GPU gates of one build state, one process per test, for todo/2026-12-16-h00.md.

  python3 -B tools/harness/h00_gpu_tests.py CHECKOUT OUT.jsonl [--limit SECONDS] [--only TEXT]

The list is a fixed choice and not "every ignored test": each entry was run on this card from the desktop
by a card script under bench/results since 2026-12-08, with the settings used there. Measurements without
a verdict are left out. NEVER add `spec_equals_plain`: next to a desktop it reset the card three times in
seven runs, the cause is unproven, and it belongs on a text console (tools/console-repro.sh).

Between two tests the card must be free again. The run stops at the first kernel message of the driver.
"""

import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
import time

from h00_card import card, kernel

SERVED = {"KV_Q8": "1", "PF_F16": "1"}
SMALL_RING = {"KV_HOT": "4096", "KV_SLOTS": "2048"}
GATES = {
    "attn": {
        "attn_vs_reference": {"ATTN_TOKENS": "800"},
        "attn_wide_same_bits": {},
        "attn_xp_same_bits": {},
    },
    "attn_sparse": {"attn_sparse_same_bits": {}},
    "attn_score_mm": {"pf_score_mm": {}},
    "gdn": {"gdn_vs_reference": {}},
    "hc": {"hc_fused_vs_reference": {}, "hc_fused_cols": {}, "hc_xp_same_bits": {}},
    "matvec": {
        "matvec_all_types": {},
        "mv_cols": {},
        "mv_unrolled_slots": {},
        "mvr_forms_same_bits": {},
        "mv_virtual_lanes": {},
    },
    "repack": {"mvd_q8_0_repack": {}},
    "swiglu_pack": {"swiglu_pack_bits": {}},
    "moe": {"moe_vs_reference": {}, "moe_cols": {}},
    "mtp": {"mtp_vs_reference": {}, "cache_append_equals_full": {}},
    "sample": {"head_and_sampler": {}},
    "sample_select": {"select_equals_sort": {}},
    "kv_host": {"kv_host_vs_device": {}},
    "load": {"upload_and_verify_all": {}},
    "e2e": {"greedy_vs_reference": {}},
    "window": {"window_vs_steps": {"KV_Q8": "1"}, "hc_plain_switch": {}},
    "prefill": {
        "prefill_vs_steps": SERVED,
        # These two hold on the F16 cache only. On Q8 see F22 in docs/harness/h00-06/findings.md.
        "prefill_layers": {},
        "prefill_pad": {},
        "prefill_mtp": SERVED,
        "prefill_attn_pair": SERVED,
    },
    "spec": {"two_turns": SERVED, "slots": SERVED, "cache_prompt_reset": SERVED},
    "tier": {
        "tier_equals_plain": {"TIER_Q8_ONLY": "1"},
        "slots_equal_plain": {"KV_SLOTS": "2048"},
        "handed_sessions": {},
        "shallow_equals_ring": {"PF_F16": "1", "PF_MAX_TOK": "512"},
    },
    "session_edge": {
        "parked_branch": SMALL_RING,
        "park_refused": SMALL_RING,
        "two_resident": SMALL_RING,
        "two_agents_alternate": {},
        "header_points": {},
        "scratch_handoff": {},
        "image_cancel": {},
    },
    "duo": {"two_agents_equal_solo": {}},
    "vit": {"tower_vs_reference": {}},
    "vit_llm": {"image_prompt": {}, "text_same_bits": {}},
}

# Fails in state A with a known cause. Reported as `known` and not as a new failure.
KNOWN = {"tier::shallow_equals_ring": "F22"}


def programs(root):
    command = [
        "cargo",
        "test",
        "-p",
        "engine",
        "--release",
        "--locked",
        "--offline",
        "--no-run",
        "--message-format=json",
    ]
    out = subprocess.run(
        command, cwd=root, check=True, capture_output=True, text=True
    ).stdout
    found = {}
    for line in out.splitlines():
        message = json.loads(line)
        if (
            message["reason"] == "compiler-artifact"
            and message.get("executable")
            and message["target"]["kind"] == ["test"]
        ):
            found[message["target"]["name"]] = message["executable"]
    return found


def run(executable, name, settings, folder, limit):
    clean = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(("PF_", "KV_", "MV", "HC_", "AMD_H20_"))
    }
    began = time.monotonic()
    process = subprocess.Popen(
        [executable, name, "--exact", "--ignored", "--nocapture"],
        cwd=folder,
        env={**clean, **settings},
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        errors="replace",
    )
    try:
        text, _ = process.communicate(timeout=limit)
    except subprocess.TimeoutExpired:
        process.terminate()
        process.communicate()
        return {"result": "timeout", "seconds": limit}
    seconds = round(time.monotonic() - began, 1)
    if process.returncode == 0 and "1 passed" in text:
        early = re.findall(r"^.*, skipped$", text, re.MULTILINE)
        return {
            "result": "skipped" if early else "ok",
            "seconds": seconds,
            **({"note": early} if early else {}),
        }
    lines = text.splitlines()
    at = next((i for i, x in enumerate(lines) if "panicked at" in x), len(lines) - 4)
    return {
        "result": "FAILED",
        "seconds": seconds,
        "note": [x[:300] for x in lines[at : at + 5]],
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("checkout", type=pathlib.Path)
    parser.add_argument("out", type=pathlib.Path)
    parser.add_argument("--limit", type=int, default=600)
    parser.add_argument("--only", default="")
    args = parser.parse_args()
    root = args.checkout.resolve()
    if not os.environ.get("AMD_ENGINE_INHIBIT"):
        os.environ["AMD_ENGINE_INHIBIT"] = "1"
        command = [
            "systemd-inhibit",
            "--what=idle:sleep",
            "--why=GPU tests",
            sys.executable,
            "-B",
            *sys.argv,
        ]
        os.execvp(command[0], command)
    route = subprocess.run(
        ["systemctl", "--user", "is-active", "--quiet", "llama-swap.service"],
        check=False,
    )
    if route.returncode == 0:
        sys.exit("a model route is running: `llm down` first")
    found, start, rows = programs(root), time.time(), []
    with args.out.open("w") as out:
        for binary, tests in GATES.items():
            for name, settings in tests.items():
                if args.only not in f"{binary}::{name}":
                    continue
                for _ in range(60):
                    if card("mem_info_vram_used") < 3 << 30:
                        break
                    time.sleep(0.5)
                else:
                    sys.exit("the card did not become free")
                row = {"test": f"{binary}::{name}", "settings": settings}
                row |= run(
                    found[binary], name, settings, root / "crates/engine", args.limit
                )
                if row["result"] == "FAILED" and row["test"] in KNOWN:
                    row["result"] = "known"
                    row["finding"] = KNOWN[row["test"]]
                rows.append(row)
                out.write(json.dumps(row) + "\n")
                out.flush()
                print(
                    row["result"],
                    row["test"],
                    row["seconds"],
                    *row.get("note", []),
                    flush=True,
                )
                if messages := kernel(start):
                    print("\n".join(messages))
                    sys.exit(
                        "driver message: stopped, find the cause before another run"
                    )
    print(
        {
            k: sum(r["result"] == k for r in rows)
            for k in ("ok", "known", "FAILED", "timeout", "skipped")
        },
        f"{time.time() - start:.0f} s",
    )
    sys.exit(any(r["result"] not in ("ok", "known") for r in rows))


if __name__ == "__main__":
    main()
