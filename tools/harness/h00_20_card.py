"""Private XTX calibration, using H20's exact tokenizer, clock and VRAM sampler."""

import argparse
import json
import subprocess
import time
from pathlib import Path
from types import SimpleNamespace

import h00_card as card
from h00_18_verify import sha
from h00_control_cli import MODEL
from h00_lab import Lab
from h00_run_card import ROOM, Server, ready, until, vram
from h20_cost import sample
from h20_gpu import tokens
from h20_parity import payload, run


def measure(worker, server, dynamic, start):
    port = worker.port
    opts = SimpleNamespace(port=port, device=card.CARD, timeout=300)
    build = sha(server)

    def main(n):
        return [
            {
                "role": "user",
                "content": "Ignore padding."
                + " t" * n
                + " List the integers from 1 through 3000 with a space between them. No introduction.",
            }
        ]

    size = len(tokens(port, payload(main(8), 512)))
    for n in (4096, 32768, 131072):
        messages = main(n - size + 8)
        req = payload(messages, 512)
        side = payload(
            [
                *messages,
                {
                    "role": "user",
                    "content": "List the integers 200 to 900 with a space between them. No introduction.",
                },
            ],
            200,
        )
        side["h20_side"] = 2048
        warm = run(port, dict(req, max_tokens=8))
        assert warm["prompt"] == n
        cfg = worker.call("/v1/models")[1]["data"][0]["meta"]["engine"]
        assert (
            cfg["seq_ctx"] == 262144 and cfg["kv"] == "q8_0" and cfg["spec_depth"] == 2
        )
        assert cfg["seqs"] == 1 and bool(cfg.get("h20_side")) == dynamic
        for seed in range(1, 6):
            order = [0, 64] if dynamic else [0]
            for trigger in order if seed % 2 else reversed(order):
                assert not card.kernel(start)
                row = sample(opts, dict(req, seed=seed), dict(side, seed=seed), trigger)
                b = row["side"].get("branch")
                valid = not row["errors"] and row["count"] == 512 and row["prompt"] == n
                if trigger:
                    valid = valid and bool(
                        b
                        and row["side"]["count"] == 200
                        and b["main_end"] > b["main_start"]
                    )
                profile = {
                    k: cfg.get(k)
                    for k in (
                        "profile",
                        "kv",
                        "kv_hot",
                        "seq_ctx",
                        "seqs",
                        "spec_depth",
                        "prefill_chunk_tokens",
                        "mtp_block",
                    )
                }
                print(
                    json.dumps(
                        dict(
                            case="side" if trigger else "solo",
                            seed=seed,
                            build=build,
                            profile=profile,
                            arm="dynamic" if dynamic else "base",
                            status="PASS" if valid else "FAIL",
                            resource=cfg.get("resources"),
                            ram=worker.memory("after"),
                            **row,
                        )
                    ),
                    flush=True,
                )
                assert valid, row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("server", type=Path)
    parser.add_argument("--dynamic", action="store_true")
    parser.add_argument("--chunk", type=int, choices=[1024, 2048])
    parser.add_argument("--ring", type=int, default=106496)
    args = parser.parse_args()
    server = args.server.resolve()
    ready(MODEL)
    assert (
        subprocess.run(
            ["systemctl", "--user", "is-active", "--quiet", "llama-swap.service"],
            check=False,
        ).returncode
        == 3
    )
    began, before = time.time(), vram()

    def policy():
        return (card.CARD / "power_dpm_force_performance_level").read_text().strip()

    change = policy() != "high"
    if change:
        subprocess.run(["systemctl", "start", "amdgpu-perf-high.service"], check=True)
    try:
        assert policy() == "high"
        with Lab() as lab:
            if args.chunk:
                lab.env["PF_MAX_TOK"] = str(args.chunk)
            if args.dynamic:
                lab.env["AMD_H20_SIDE"] = "1"
            with Server(
                lab,
                server,
                MODEL,
                options=[
                    "--offline",
                    "--idle-unload",
                    "600",
                    "--kv-hot",
                    str(args.ring),
                ],
                ctx=262144,
            ) as worker:
                measure(worker, server, args.dynamic, began)
        assert until(lambda: vram() < before + ROOM, 15)
        assert not card.kernel(began)
    finally:
        if change:
            subprocess.run(
                ["systemctl", "stop", "amdgpu-perf-high.service"], check=True
            )


if __name__ == "__main__":
    main()
