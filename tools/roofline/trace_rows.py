"""Join dispatch intervals with validated chunk, routing and stage records."""

import json
from collections import Counter
from hashlib import sha256

from trace_input import CONFIG, VARIANT, require, round_metadata
from work import (
    BAND,
    FMA,
    above_compute,
    count,
    dense,
    expert,
    gdn,
    histogram,
    pad,
    routing,
    score,
    sparse,
    topk,
    unpack,
)


def broad_family(phase):
    """Map each timed phase to exactly one coarse group, including waits."""
    if phase.startswith("moe_"):
        return "moe"
    if phase.startswith("gdn_"):
        return "gdn"
    if phase.startswith("attn_") or phase in {
        "score",
        "topk",
        "union",
        "stage_clear",
        "stage",
        "pair",
        "independent",
        "causal",
    }:
        return "attention"
    if phase in ("mixer", "mtp", "diagnostic"):
        return phase
    return "other"


def derive(op, chunk, histogram_row, stage, offsets):
    """Only apply rules to recognized compiled paths. Preserve unknown quantities."""
    name = op["name"].split(":")[0]
    spec = [int(x) for x in op.get("spec", "-").split(",") if x not in ("-", "")]
    grid = tuple(map(int, op["grid"].split(",")))
    m, n, k = map(int, op.get("mnk", "0,0,0").split(","))
    real, padded = chunk["n"], chunk["pad"]
    streams = 4 if op.get("role", "").endswith("mtp_eh") else 1
    if op["phase"] == "mtp" and min(m, n, k):
        # The draft-cache path can issue two tiles per chunk. Only the last
        # can contain dummy tokens. Weight-decode operations have n == 0.
        key = ("mtp", op["role"], m, k)
        real = min(n // streams, real - offsets[key])
        offsets[key] += n // streams
        if real <= 0:
            raise ValueError("unexpected extra MTP tile")
    if name in ("gemm_f16", "gemm_f16i") and min(m, n, k) and len(spec) >= 3:
        return dense(
            m, n, k, min(n, real * streams), spec, grid[2], name == "gemm_f16i"
        )
    if (
        name == "pf_hc_upmix"
        and m == 8192
        and k == 256
        and len(spec) >= 4
        and not spec[2]
    ):
        # Four 2048-stream tiles per wave. No external intermediate gating matrix.
        a, b = 2 * m * k, 2 * pad(n) * k
        other = (m * n + 4 * n + m) * 4
        repeated = a * (pad(n) // (16 * spec[1])) + b * (2048 // (16 * spec[3]))
        return count(
            "fp16",
            "fused HC, up product only",
            FMA * m * real * k,
            FMA * m * pad(n) * k,
            a + b + other,
            n * 2048 * 6,
            repeated + 3 * m * n * 4,
            weight_bytes=a,
            activation_bytes=b,
        )
    if (
        name.startswith("gemm_exp")
        and histogram_row
        and name.split("_", 2)[-1] in ("iq4_xs", "q4_k", "q5_k")
    ):
        return expert(name, op["phase"] == "moe_down", spec, histogram_row)
    if name in (
        "pf_attn_score",
        "pf_attn_pair",
        "pf_attn_independent",
        "pf_attn_causal",
    ):
        key = (op["layer"], "score" if name == "pf_attn_score" else "sparse")
        offset = offsets[key]
        offsets[key] += 64
        pos, cols = chunk["pos"] + offset, min(64, real - offset)
        if cols <= 0:
            raise ValueError(f"too many rounds at {pos}")
        if name == "pf_attn_score":
            result = score(pos, cols, spec[0] if spec else 0)
        elif name == "pf_attn_causal":
            result = count("mixed", "causal boundary tiles not modeled")
        else:
            result = sparse(pos, cols, grid[0], name == "pf_attn_pair")
        return dict(result, round_pos=pos, round_cols=cols)
    if name in ("pf_gdn_conv", "pf_gdn_delta", "gdn_gnorm"):
        return gdn(name, real, padded)
    if name == "pf_stage" and stage:
        b = stage["stage_bytes"]
        return count(
            "transfer",
            "stage payload only, excludes map and atomics",
            0,
            0,
            b,
            b,
            b,
            logical_host_read_bytes=b,
            elements=stage["staged"],
        )
    if op.get("bytes"):
        b = int(op["bytes"])
        read = 0 if "fill" in name else b
        return count("transfer", "buffer payload", 0, 0, read, b, read)
    if name.startswith(("dq_", "dqi_")) and m and k:
        return unpack(name, m, k, op.get("planes"))
    if name.startswith(("dq_", "dqi_")) or name == "pack16":
        # For this model K is a multiple of 256. Padded rows and columns are
        # multiples of 64, so each 256-thread group covers a complete tile.
        values = grid[0] * 256 * 16
        planes = op.get("planes")
        return count(
            "packing",
            "padded destination elements",
            write=2 * values * planes if planes else None,
            elements=values,
        )
    if name in ("attn_topk", "attn_topk_wide1", "attn_topk_wide2"):
        # The immediately preceding score dispatch retained the round offset.
        offset = offsets[op["layer"], "score"] - 64
        if offset >= 0:
            return topk(
                name,
                chunk["pos"] + offset,
                grid[0],
                chunk["ctx"] // 131072,
                spec[0] if spec else 8,
            )
        return count("integer", "top-k columns", elements=grid[0])
    if name in ("pf_moe_sort", "moe_route", "pf_moe_gather") and histogram_row:
        return routing(name, grid[0] * 2, histogram_row, op.get("planes"))
    return count("unknown", "unmodeled dispatch")


def metadata(run):
    return dict(
        {k: run[k] for k in CONFIG},
        schema=1,
        phase="prefill",
        spec_depth=run.get("spec"),
        execution=run.get("format", "unknown"),
        kv=run.get("kv", "unknown"),
        shader_id=None,
        vram_read_bytes=None,
        vram_write_bytes=None,
        pcie_read_bytes=None,
        pcie_write_bytes=None,
        counter_source="unknown",
        measured_on_gpu=False,
        vram_read_bytes_source="unknown",
        vram_write_bytes_source="unknown",
        pcie_read_bytes_source="unknown",
        pcie_write_bytes_source="unknown",
    )


def memory(op, c, stage):
    if op["name"] == "pf_stage":
        return "host_to_device"
    if (
        op["name"].startswith("pf_attn_")
        and op["phase"] == "independent"
        and c["form"] == "ring"
        and (not stage or stage["fallback_cells"])
    ):
        return "device_with_possible_host_fallback"
    if op["phase"] == "ple" and op["name"] == "pack16":
        return "mapped_bar_to_device"
    if op["phase"] in ("embed", "diagnostic", "rest"):
        return "unspecified"
    return "device"


def dispatch(op, base, chunk, hist, stages, offsets, shaders):
    layer = (op["layer"],)
    detail = derive(
        op, dict(chunk, ctx=base["ctx"]), hist.get(layer), stages.get(layer), offsets
    )
    fields = {k: v for k, v in op.items() if k not in ("phase", "pos")}
    shader_id = op.get("shader", "-")
    if shaders and op["dispatches"]:
        require(shader_id in shaders, "unknown shader " + shader_id)
    fields.update(
        family=op["phase"],
        memory=memory(op, chunk, stages.get(layer)),
        shader_id=shader_id,
        shader_sha256=shaders.get(shader_id),
        time_source="gpu_dispatch_interval",
        measured_on_gpu=True,
        scope="dispatch",
        **detail,
    )
    sample = {**base, **fields}
    sample["above_nominal_compute"] = above_compute(
        sample["device"], sample["format"], sample["executed_flops"], sample["gpu_ns"]
    )
    key = json.dumps([sample.get(k) for k in VARIANT], separators=(",", ":"))
    sample["variant"] = sha256(key.encode()).hexdigest()[:24]
    return sample


def chunk_rows(meta, items, shaders):
    c = items["chunk"][()]
    pos = c["pos"]
    base = dict(
        meta,
        form=c["form"],
        start_pos=pos,
        end_pos=pos + c["n"],
        tokens=c["n"],
        pad=c["pad"],
        depth=(pos // BAND) * BAND,
    )
    yield dict(
        base,
        scope="host_chunk",
        family="chunk",
        time_source="host_monotonic",
        memory="mixed",
        raw=c,
    )
    if items["rf_gather"]:
        g = items["rf_gather"][()]
        yield dict(
            base,
            scope="host_gather",
            family="ple_gather",
            raw=g,
            memory="host",
            time_source="host_monotonic",
            logical_write_bytes=g["bytes"],
            logical_write_bytes_source="derived",
        )
    for s in items["stage"].values():
        yield dict(
            base,
            scope="layer_stage",
            family="stage",
            layer=s["layer"],
            raw=s,
            memory="host_to_device",
            time_source="untimed",
            logical_host_read_bytes=s["logical_h2d_bytes"],
            logical_host_read_bytes_source="derived",
        )
    rf = items["rf"].get(())
    if rf:
        yield dict(
            base,
            scope="gpu_chunk",
            family="chunk",
            time_source="gpu_span",
            memory="mixed",
            raw=rf,
            gpu_ns=rf["gpu_ns"],
            measured_on_gpu=True,
            **round_metadata(meta["sha"], rf),
        )
        for v in items["rf_phase"].values():
            yield dict(
                base,
                scope="gpu_phase",
                family=v["phase"],
                broad_family=broad_family(v["phase"]),
                time_source="gpu_ranges",
                memory="mixed",
                raw=v,
                gpu_ns=v["gpu_ns"],
                measured_on_gpu=True,
                barriers=v["barriers"],
                dispatches=v["dispatches"],
            )
    if items["dc3"]:
        require(not rf, "DC3 timings overlap RF spans")
        times = {v["chunk_us"] for v in items["dc3"].values()}
        require(len(times) == 1, "DC3 span mismatch")
        yield dict(
            base,
            scope="gpu_chunk",
            family="chunk",
            time_source="dc3_gpu_span",
            memory="mixed",
            gpu_ns=round(times.pop() * 1000),
            measured_on_gpu=True,
        )
        for v in items["dc3"].values():
            for key, value in v.items():
                if key.endswith("_us") and key != "chunk_us" and value:
                    yield dict(
                        base,
                        scope="gpu_phase",
                        family=key[:-3],
                        broad_family=broad_family(key[:-3]),
                        memory="mixed",
                        time_source="dc3_ranges",
                        layer=v["layer"],
                        gpu_ns=round(value * 1000),
                        measured_on_gpu=True,
                    )
    hist = {}
    for key, v in items["rf_moe"].items():
        h = histogram(
            list(map(int, v["counts"].split(","))),
            list(map(int, v["real_counts"].split(","))),
        )
        require(
            h["real_pairs"] == 8 * c["n"] and h["routed_pairs"] == 8 * v["routed"],
            "MoE pair count mismatch",
        )
        hist[key] = h
        yield dict(
            base,
            scope="routing",
            family="moe_sort",
            layer=v["layer"],
            raw=v,
            **h,
            time_source="untimed",
            memory="device",
        )
    offsets = Counter()
    for _, op in sorted(items["rf_op"].items()):
        yield dispatch(op, base, c, hist, items["stage"], offsets, shaders)
