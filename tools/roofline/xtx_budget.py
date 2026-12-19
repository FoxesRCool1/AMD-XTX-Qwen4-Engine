"""CPU checks for bounded Q8 prefill using an existing server heap plan."""

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from xtx_guard import RESERVE, require

U64 = (1 << 64) - 1
U32 = (1 << 32) - 1
ARENA = 2 << 30
PAGE = 2048


def checked(n, maximum=U64):
    require(type(n) is int and 0 <= n <= maximum, f"invalid size or overflow: {n}")
    return n


def add(*values):
    return checked(sum(map(checked, values)))


def mul(a, b):
    return checked(checked(a) * checked(b))


def budget(plan, tokens, pages, storage_range, allocation):
    ctx, hot = plan["ctx"], plan["hot"]
    b = plan["buffers"]
    s = plan["snapshot"]
    w = plan["weights"]
    require(
        plan["fits"] and plan["kv"] == "q8" and plan["seqs"] == 1 and plan["spec"] == 2,
        "requires a fitting one-slot Q8 MTP plan",
    )
    require(
        ctx in (524288, 786432, 1048576)
        and 0 < tokens < ctx
        and pages in (256, 280)
        and 0 < hot < ctx
        and hot % 1024 == 0,
        "invalid context, pages or ring",
    )
    require(plan["chunk"] == 2048 and plan["batch"] == 8192, "unexpected batching")
    require(s["device"]["index"] != s["bar"]["index"], "expected split XTX heaps")
    for group in [w, plan["need"], b]:
        for n in group.values():
            if n is not None:
                checked(n)
    ring = mul(hot, 1088)
    index = add(mul(ctx, 64), 2048)
    pool = mul(mul(pages, PAGE), 1088)
    owner = mul(10, add(ring, index))
    require(ring >= index and pool <= mul(10, ring), "sweep owner overlap")
    layer = mul(ctx, 1088)
    require(
        b["host_kv"] == mul(11, layer) and b["kv"] == mul(11, add(ring, index)),
        "incomplete host or device KV layout",
    )
    require(b["checkpoints"] == 1589133312, "unexpected checkpoint layout")
    stage = add(b["checkpoints"] // 24, mul(11, mul(tokens // 4, 256)))
    # AMDKV002 has a 48-byte header plus IDs, at most one chunk end per
    # position, logical state and a trailing SHA-256. No disk addresses.
    payload = add(stage, mul(11, mul(tokens, 1088)))
    file_limit = add(48, 32, mul(8, tokens), payload)
    require(file_limit <= 16 << 30, "snapshot v2 file limit exceeded")
    checked(file_limit, sys.maxsize)
    checked(mul(ctx, 2) - 1, U32)
    checked(mul(ctx // 4, 128) - 1, U32)
    checked(mul(pages, PAGE) - 1, U32)
    buffers = {
        "sweep_owner": owner,
        "host_layer": layer,
        "prefill": b["prefill"],
        "promotion_per_layer": b["slot_bytes"] // 11,
        "snapshot_stage": stage,
    }
    for size in buffers.values():
        checked(
            size, min(ARENA, sys.maxsize, checked(allocation), checked(storage_range))
        )
        require(size % 256 == 0, "misaligned buffer")
    after = add(w["device"], b["decoder_including_kv"], b["prefill"])
    bar = add(w["bar"], b["bar"])
    require(
        after + b["driver_slack"] + b["device_keep"] == plan["need"]["device"]
        and bar == plan["need"]["bar"],
        "unaccounted device growth",
    )
    board = add(after, bar, b["driver_slack"], RESERVE)
    live = add(w["host"], b["host_kv"], b["checkpoints"], b["park_target"])
    upload = add(w["host"], b["staging"])
    restore = add(live, stage)
    ram = add(live, b["gather_ram"], b["ple_mapping"])
    return {
        "ctx": ctx,
        "rendered": tokens,
        "room": ctx - tokens,
        "prefill": tokens - 1,
        "batch_tail": divmod(tokens - 1, 8192),
        "pages": pages,
        "pool_alias_bytes": pool,
        "layer_bytes": layer,
        "pool_minus_layer": pool - layer,
        "transition_after": min(tokens - 1, pages * PAGE),
        "individual_buffers": buffers,
        "snapshot_v2_max": file_limit,
        "park_fits_payload": payload <= b["park_limit"],
        "upload": {
            "device": w["device"],
            "bar": w["bar"],
            "host": upload,
            "ram": add(upload, b["ple_mapping"]),
        },
        "serving": {"device": after, "bar": bar, "host": live, "ram": ram},
        "restore": {
            "host": restore,
            "ram": add(ram, stage),
            "disk_two_generations": mul(2, file_limit),
            "host_if_two_full_mirrors": add(restore, b["host_kv"]),
        },
        "device_budget_margin": s["device"]["free"] - board,
        "host_budget_margin": s["host"]["free"] - add(restore, b["system_keep"]),
        "ram_budget_margin": s["ram"] - add(ram, stage, b["system_keep"]),
    }


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("plan", type=Path)
    p.add_argument("--tokens", type=int, required=True)
    p.add_argument("--pages", type=int, choices=[256, 280], default=280)
    p.add_argument("--storage-range", type=int, required=True)
    p.add_argument("--max-allocation", type=int, required=True)
    a = p.parse_args()
    print(
        json.dumps(
            budget(
                json.loads(a.plan.read_text()),
                a.tokens,
                a.pages,
                a.storage_range,
                a.max_allocation,
            ),
            indent=2,
        )
    )
