"""RF06–08. Count shader work and model operand traffic. No hardware counters."""

import math

FMA = 2
WMMA = FMA * 16**3
BAND = 16_384
NOMINAL = {"fp16": (123e12, 960e9), "fp32": (61.4e12, 960e9)}
BOUNDARIES = ("logical", "modeled", "vram", "pcie")
TRAFFIC = tuple(f"{b}_{d}_bytes" for b in BOUNDARIES for d in ("read", "write"))
METRICS = (
    "useful_flops",
    "executed_flops",
    "elements",
    "logical_host_read_bytes",
    *TRAFFIC,
)


def above_compute(device, fmt, flops, ns):
    """Flag suspect attribution independently of the memory traffic model."""
    if "7900 XTX" not in device or fmt not in NOMINAL or not flops or not ns:
        return None
    return flops * 10**9 > ns * int(NOMINAL[fmt][0])


def seconds(value, unit):
    if not math.isfinite(value) or value < 0:
        raise ValueError(f"invalid duration {value}")
    return value / {"s": 1, "ms": 1000, "us": 10**6, "ns": 10**9}[unit]


def byte_count(value, unit):
    return value * {"B": 1, "GB": 10**9, "GiB": 1 << 30}[unit]


def elapsed_ticks(first, last, bits):
    if not 1 <= bits <= 64:
        raise ValueError("invalid timestampValidBits")
    return (last - first) % (1 << bits)


def roof(f, b, t, peak, bandwidth):
    """Use FLOP/s, bytes/s and seconds throughout. Never clamp a projection."""
    if any(
        v is None or v <= 0 or not math.isfinite(v) for v in (f, b, t, peak, bandwidth)
    ):
        return {}
    intensity = f / b
    bound = min(peak, intensity * bandwidth)
    return {
        "flop_per_byte": intensity,
        "tflops": f / t / 1e12,
        "gb_s": b / t / 1e9,
        "roof_tflops": bound / 1e12,
        "knee": peak / bandwidth,
        "fraction": f / t / bound,
        "ideal_s": max(f / peak, b / bandwidth),
    }


def pad(n, width=64):
    return (n + width - 1) // width * width


def groups(end):
    """Sum floor((p + 1) / 4) for zero-based positions 0 <= p < end."""
    q, r = divmod(end, 4)
    return q * (2 * q - 1 + r)


def count(
    fmt,
    note,
    useful=None,
    executed=None,
    read=None,
    write=None,
    repeated=None,
    stores=None,
    **extra,
):
    out = dict(
        format=fmt,
        evidence=note,
        useful_flops=useful,
        executed_flops=executed,
        logical_read_bytes=read,
        logical_write_bytes=write,
        modeled_read_bytes=repeated,
        modeled_write_bytes=stores if stores is not None else write,
        **extra,
    )
    for k in METRICS:
        if out.setdefault(k, None) is None:
            out[k + "_source"] = "unknown"
        elif k.startswith("modeled_"):
            out[k + "_source"] = "model"
        else:
            out[k + "_source"] = "derived"
    return out


def dense(m, n, k, real, spec, segs, integer=False):
    """gemm_f16(.comp) and gemm_f16i. K segments partition work, each stores a partial."""
    mp, np = pad(m), pad(n)
    tm, tn = 16 * spec[1], 16 * spec[2]
    base = FMA * mp * np
    out = 4 * mp * np
    if integer:
        # Two products over K and one 16-wide min correction per superblock.
        blocks = k // 256
        executed = base * (2 * k + blocks * 16)
        weights = mp * (k * 2 + blocks * 40)
        acts = np * (k * 4 + blocks * 32)
        read_c = (blocks - 1) * out
        stores = blocks * out
        rule = "FP16 integer tiles + hi/lo + min correction, C per superblock"
    else:
        split = spec[3] if len(spec) > 3 else 0
        wa, wb = 1 + int(split in (1, 2)), 1 + int(split in (1, 3))
        executed = base * k * (wa + wb - 1)
        weights, acts = 2 * mp * k * wa, 2 * np * k * wb
        read_c, stores = 0, out * segs
        rule = "FP16 tiles + FP32 partials, split=" + str(split)
    return count(
        "fp16",
        rule,
        FMA * m * real * k,
        executed,
        weights + acts + read_c,
        stores,
        weights * (np // tn) + acts * (mp // tm) + read_c,
        weight_bytes=weights,
        activation_bytes=acts,
    )


def histogram(counts, real_counts):
    if (
        len(counts) != 256
        or len(real_counts) != 256
        or any(x < y or y < 0 for x, y in zip(counts, real_counts))
    ):
        raise ValueError("invalid routing histogram")
    real = sum(real_counts)
    padded = sum(pad(x, 16) for x in counts)
    return {
        "real_pairs": real,
        "routed_pairs": sum(counts),
        "padded_pairs": padded,
        "items": sum((x + 127) // 128 for x in counts),
        "experts": sum(x > 0 for x in counts),
        "occupancy": real / padded if padded else None,
    }


def expert(name, down, spec, h):
    # pf_moe_sort rounds each expert separately. Inactive waves decode but skip MMAs.
    fused = name.startswith("gemm_expgu_")
    int2 = name.startswith(("gemm_expi_", "gemm_exps_"))
    split = spec[0] if spec and not (int2 or fused) else 0
    m, k = (2048, 512) if down else (512, 2048)
    block = {"iq4_xs": 136, "q4_k": 144, "q5_k": 176}[name.split("_", 2)[2]]
    planes = 2 if fused else 1
    weights = planes * m * (k // 256) * block
    n = h["padded_pairs"]
    acts = 2 * n * k * (1 + int(int2 or split in (1, 3)))
    extra = 0
    if name.startswith("gemm_expi_"):
        extra = 16 * (k // 256)
        acts += n * extra * 2
    products = 2 if int2 else {0: 1, 1: 3, 2: 2, 3: 2}[split]
    f = FMA * planes * m
    return count(
        "fp16",
        "packed experts + tiled operands, matrix products only",
        f * k * h["real_pairs"],
        f * (k * products + extra) * n,
        weights * h["experts"] + acts,
        n * m * (2 if fused else 4),
        weights * h["items"] + acts * (m // 16),
        weight_bytes=weights * h["experts"],
        activation_bytes=acts,
        **h,
    )


def score(pos, cols, split):
    # pf_attn_score uses 64 columns even for the final partial round.
    valid = groups(pos + cols) - groups(pos)
    blocks = (pos + cols) // 4
    rounded = pad(blocks, 32)
    keys = 2 * rounded * 128
    q = 2 * 64 * 4 * 128 * (1 + split)
    f = FMA * 4 * 128
    return count(
        "fp16",
        "4x128 scores, 32x64 tiles, hi/lo=" + str(split),
        f * valid,
        f * 64 * rounded * (1 + split),
        keys + q if rounded else 0,
        4 * valid,
        4 * keys + q * 2 * (rounded // 32),
        elements=valid,
        query_bytes=q if rounded else 0,
        key_bytes=keys,
    )


def sparse(pos, cols, parts, paired=False):
    # pf_attn_tiles.glsl. Dense pairs share the union, even with masked tails.
    visible = [4 * min(t // 4, 512) + t % 4 for t in range(pos + 1, pos + cols + 1)]
    if paired and pos + cols >= 2052:
        return count("mixed", "unknown sparse pair union")
    cells = sum(visible)
    chunks = [(v + 127) // 128 for v in visible]
    # Dense pair union equals the longer prefix. Odd tails are unpaired.
    active = sum(chunks)
    visits = cells
    if paired:
        active = sum(chunks[1::2]) + (chunks[-1] if cols % 2 else 0)
        visits = sum(visible[1::2]) + (visible[-1] if cols % 2 else 0)
    # 2 KV heads, 8 waves, 16 QK + 16 PV cooperative products. No exp/softmax FLOPs.
    executed = active * 2 * 8 * 32 * WMMA
    writes = 16 * (sum(chunks) * 256 + cols * parts * 2) * 4
    kv = visits * 2 * 2 * 272
    query = 4096 * 4
    return count(
        "fp16",
        "mixed Q8 KV + WMMA only, KV per visit, excludes maps and softmax",
        4 * 16 * 256 * cells,
        executed,
        kv + cols * query,
        writes,
        kv + sum(chunks) * query,
        elements=cells,
        kv_bytes=kv,
        query_bytes=cols * query,
        active_partials=active,
    )


def gdn(name, n, padded):
    if name == "pf_gdn_conv":
        # Four-tap convolution. No transcendental or reduction estimate.
        width = 8192
        flops = FMA * 4 * width
        return count(
            "fp32",
            "4-tap convolution only, excludes SiLU and norm",
            flops * n,
            flops * padded,
            (4 + padded + 3) * width * 4,
            padded * width * 4,
            8 * padded * width * 4,
        )
    if name == "pf_gdn_delta":
        # Delta update, decay and two dot products. Ignore replicated scalar
        # gates, subgroup shuffles, row residual and output scaling.
        state = 32 * 128 * 128
        f = state * (1 + FMA * 3) * n
        inputs = n * (8192 + 64) + 64
        reread = 512 * ((n + 1) * (2 * 128 + 8 + 2) + 2)
        return count(
            "fp32",
            "decay, 2 dots and rank-1 update only, gates omitted",
            f,
            f,
            (state + inputs) * 4,
            (state + padded * 4096) * 4,
            (state + reread) * 4,
        )
    # Gated norm writes 32 heads of 128 channels. Reuse 128 gamma values.
    return count(
        "mixed",
        "gated norm elements only",
        read=4 * (2 * n * 4096 + 128),
        write=4 * n * 4096,
        repeated=4 * n * 4096 * 3,
        elements=n * 4096,
    )


def topk(name, pos, cols, slices, loads=8):
    # attn_topk(.glsl), attn_topk_wide1/2.comp. Selection uses three radix
    # passes, 11/11/10 bits. Later-pass histogram increments are data-dependent.
    keys = stores = clamped = index_reads = 0
    for end in range(pos + 1, pos + cols + 1):
        nv = end // 4
        if name == "attn_topk_wide1":
            for j in range(slices):
                part = min(32768, max(0, nv - 32768 * j))
                if part > 512:
                    keys += part
                    clamped += pad(part, 8192)
                stores += 1024 - (part if part <= 512 else 0)
        else:
            stores += min(nv, 512) + 1
            if nv <= 512:
                continue
            if name == "attn_topk_wide2":
                keys += slices * 512
                clamped += pad(slices * 512, 1024)
                index_reads += 512
            else:
                keys += nv
                clamped += pad(nv, 1024 * loads)
    return count(
        "integer",
        "radix selection, clamped load model, excludes position scalar",
        read=4 * (keys + index_reads),
        write=4 * stores,
        repeated=4 * (clamped + index_reads),
        elements=keys,
        first_pass_atomics=keys,
        radix_bits=32 * keys,
        round_pos=pos,
        round_cols=cols,
    )


def routing(name, pairs, h, planes):
    slots = h["routed_pairs"]
    if name == "pf_moe_sort":
        # The second scan performs additional data-dependent comparisons.
        max_items = 256 + slots // 128
        max_pairs = pad(slots + 256 * 15, 256)
        writes = 4 * (max_pairs + max_items + 2 * slots + 3 * h["items"])
        return count(
            "routing",
            "two expert scans, first-scan equality count",
            read=slots * 4,
            write=writes,
            repeated=slots * 4 * 256 * 2,
            elements=slots,
            first_scan_equalities=256 * slots,
        )
    if name == "pf_moe_gather":
        return count(
            "routing",
            "slot map and FP32 activations to f16 planes",
            read=4 * (pairs + slots // 8 * 2048),
            write=2 * pairs * 2048 * planes if planes else None,
            repeated=4 * (128 * pairs + slots * 2048),
            elements=slots,
        )
    return count("routing", "routed pairs", elements=slots)


def unpack(name, m, k, planes):
    # GGML blocks include scales and metadata. No extra matrix for fused decode.
    blocks = {
        "f32": (1, 4),
        "bf16": (1, 2),
        "q8_0": (32, 34),
        "q4_k": (256, 144),
        "q5_k": (256, 176),
        "q6_k": (256, 210),
        "iq4_xs": (256, 136),
    }
    ty = name.split("_", 1)[1]
    if ty not in blocks:
        return count("unknown", "unknown weight format")
    size, b = blocks[ty]
    if k % size:
        raise ValueError("partial GGML block")
    writes = 2 * pad(m) * k * planes if planes else None
    if name.startswith("dqi_"):
        writes = pad(m) * (2 * k + k // 256 * 40)
    return count(
        "packing",
        "GGML block payload and materialized weight tiles",
        read=m * (k // size) * b,
        write=writes,
        elements=m * k,
    )
