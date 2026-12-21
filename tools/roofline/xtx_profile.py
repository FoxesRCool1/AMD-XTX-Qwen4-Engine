"""Fixed single-slot context profiles and client selection for XTX checks."""

import argparse
import os
import sys
from pathlib import Path

from xtx_guard import require

DEPTHS = (524289, 655360, 786432, 917504, 1000000)


def host_layers(args):
    # The archived controls and series always use eight host layers.
    return getattr(args, "host_layers", 8)


def layout(args):
    if args.action == "capacity":
        args.ctx = 786432 if args.tokens < 786432 else 1048576
    elif args.action != "serve":
        require(args.ctx == 524288, "use capacity for extended tests")
    elif args.ctx > 524288:
        args.tokens = None
    if args.ctx == 524288:
        require(args.pages == 280, "500K requires 280 pages")
        args.hot = 90112
    else:
        args.hot = 65536


def profile(args):
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(
            ("AMD_ENGINE_", "PF_", "KV_", "CRIMSON_", "ATTN_", "LOAD_", "DECODE_")
        )
    }
    settings = {
        "AMD_ENGINE_MODEL": str(args.model),
        "AMD_ENGINE_DEVICE": "7900 XTX",
        "PF_KV_BUDGET": "1",
        "PF_STAGE_EXTEND": "1",
        "PF_BATCH_TOK": "8192",
        "PF_MAX_TOK": "2048",
        "PF_KV_SWEEP": "pinned",
        "PF_KV_SWEEP_PAGES": "280",
    }
    if getattr(args, "fixed_experts", False):
        settings["CRIMSON_EK"] = "fixed"
    # Serve uses the engine default. Recorded reference tests stay pinned.
    choice = getattr(args, "xtx_prefill", None)
    if choice is not None or args.action != "serve":
        settings["PF_XTX_PREFILL"] = "1" if choice else "0"
    else:
        del settings["PF_BATCH_TOK"], settings["PF_MAX_TOK"]
    if getattr(args, "compact_prefill", False):
        require(
            args.ctx == 524288
            and args.pages == 280
            and host_layers(args) == 8
            and choice is True,
            "compact prefill requires the 512K XTX profile",
        )
        settings.pop("PF_BATCH_TOK")
        settings["PF_XTX_COMPACT"] = "1"
    if args.action == "cancel":
        settings["PF_KV_CANCEL_PROBE"] = "1"
    cmd = [
        str(args.build),
        "--offline",
        "--device",
        "7900 XTX",
        "--ctx",
        str(args.ctx),
        "--experimental-context",
        "--kv",
        "q8",
        "--seqs",
        "1",
        "--spec",
        "2",
        "--kv-hot",
        str(args.hot),
        "--host-expert-layers",
        str(host_layers(args)),
    ]
    if args.ctx > 524288:
        # Keep every position in host history. Only the optional decode
        # promotion cache is smaller. One dispatch promotes at most 2048 blocks.
        settings.update(
            PF_KV_SWEEP="bounded", PF_KV_SWEEP_PAGES=str(args.pages), KV_SLOTS="2048"
        )
        if args.action == "capacity":
            settings["PF_KV_BOUNDED_TRACE"] = "1"
        cmd.extend(["--confirm-context", str(args.ctx)])
    return env | settings, settings, cmd


def client(args):
    tools = Path(__file__).resolve().parent
    head = [sys.executable, "-IB"]
    if args.action == "capacity":
        return head + [
            str(tools / "kv_capacity.py"),
            "--port",
            str(args.port),
            "--tokens",
            str(args.tokens),
            "--pages",
            str(args.pages),
            "--out",
            str(args.out),
        ]
    if args.action == "cancel":
        return head + [
            str(tools / "kv_disconnect.py"),
            "--port",
            str(args.port),
            "--out",
            str(args.out),
            "--pages",
            "280",
            "--reference",
            str(args.reference),
            "--phase",
            args.phase,
        ]
    if args.action in ("continuation", "tools"):
        return head + [
            str(
                tools / ("kv_tools.py" if args.action == "tools" else "kv_continue.py")
            ),
            "--port",
            str(args.port),
            "--tokens",
            str(args.tokens),
            "--out",
            str(args.out / (args.action + ".jsonl")),
        ]
    return head + [
        str(tools / "kv_capture.py"),
        "--port",
        str(args.port),
        "--workload",
        args.action,
        "--arm",
        "pinned280",
        "--host-layers",
        str(host_layers(args)),
        "--out",
        str(args.out / "client.json"),
        "--warm-turn",
    ]


def active_prefill(engine, settings):
    """Use the loaded device's decision, with support for pre-V7 manifests."""
    flag = settings.get("PF_XTX_PREFILL")
    active = engine.get("xtx_prefill", flag == "1")
    require(isinstance(active, bool), "missing active prefill mode")
    require(flag is None or active == (flag == "1"), "prefill override mismatch")
    return active


def ready(api, args, write):
    try:
        status = api.send("/health")
        require(not status.get("load_refused"), "load refused")
        if not status["loaded"]:
            return False
    except ConnectionRefusedError:
        return False
    data = api.send("/v1/models")
    write(args.out / "models.json", data)
    spec = data["data"][0]["meta"]["engine"]
    for k, v in {
        "ctx": args.ctx,
        "seq_ctx": args.ctx,
        "kv_hot": args.hot,
        "kv": "q8_0",
        "seqs": 1,
        "spec_depth": 2,
        "prefill_format": "f16",
        "prefill_chunk_tokens": 2048,
        "prefill_batch_tokens": 16384
        if getattr(args, "compact_prefill", False)
        else 8192,
        "host_expert_layers": host_layers(args),
        "experimental_context": True,
        "trained_context": 1048576,
    }.items():
        require(spec[k] == v, f"unexpected {k}={spec[k]}")
    require(
        spec["offline"]
        and spec["mtp_active"]
        and spec["capabilities"]["internal_positions"] == 0,
        "model contract mismatch",
    )
    return True


def parse_args(description):
    arg = argparse.ArgumentParser(description=description)
    arg.add_argument(
        "--xtx-prefill",
        action=argparse.BooleanOptionalAction,
        help="require V7 or disable it (serve defaults to auto, tests to off)",
    )
    arg.add_argument(
        "--host-layers",
        type=int,
        choices=[8, 9],
        default=8,
        help="host expert layers (8 for historical controls, 9 for additional VRAM headroom)",
    )
    arg.add_argument(
        "--compact-prefill",
        action="store_true",
        help="use compact 16K expert batches for the 512K XTX server",
    )
    arg.add_argument(
        "--compact-hot",
        type=int,
        choices=[61440, 90112],
        help="GPU ring positions with --compact-prefill (default 90112)",
    )
    arg.add_argument(
        "--fixed-experts",
        action="store_true",
        help="keep the original host expert addresses throughout decode",
    )
    arg.add_argument("--out", type=Path, required=True)
    arg.add_argument("--build", type=Path, required=True)
    arg.add_argument("--model", type=Path, required=True)
    arg.add_argument("--port", type=int, default=18349)
    arg.add_argument(
        "--action",
        choices=["rf", "code", "continuation", "tools", "cancel", "serve", "capacity"],
        required=True,
    )
    arg.add_argument("--timeout", type=int, default=1200)
    arg.add_argument("--reference", type=Path)
    arg.add_argument(
        "--phase", choices=["queued", "decode", "batch", "handoff", "late"]
    )
    arg.add_argument("--tokens", type=int, choices=DEPTHS)
    arg.add_argument("--pages", type=int, choices=[256, 280], default=280)
    arg.add_argument("--ctx", type=int, choices=[524288, 786432, 1048576])
    args = arg.parse_args()
    if (args.action == "capacity") != (args.tokens is not None):
        arg.error("--tokens is required only for capacity")
    if args.action != "serve" and args.ctx is not None:
        arg.error("--ctx is for serve only. Tests have fixed window sizes.")
    if args.action == "cancel" and not (args.phase and args.reference):
        arg.error("cancel requires --phase and a 98592-token --reference")
    args.ctx = args.ctx or 524288
    args.tokens = args.tokens or 500000
    if args.compact_prefill:
        if (
            args.action != "serve"
            or args.ctx != 524288
            or args.host_layers != 8
            or args.xtx_prefill is False
        ):
            arg.error(
                "--compact-prefill requires serve, 524288 positions, eight host layers and V7"
            )
        args.xtx_prefill = True
    layout(args)
    if args.compact_hot is not None:
        if not args.compact_prefill:
            arg.error("--compact-hot requires --compact-prefill")
        args.hot = args.compact_hot
    return args
