"""Validated arithmetic work and payload counts for the calibration probes."""


def require(cond, message):
    if not cond:
        raise ValueError(message)


def arithmetic(work, evidence):
    """Only credit the counted inner operations for a matching compiler dump."""
    if not work["flops"]:
        return True
    require(work["key"].startswith(("fp16_", "fp32_")), "unexpected FLOPs")
    threads = work["groups"] * work["local"]
    matrix = work["shader"] == "xp_rf_matrix"
    count = (threads // 32 * 4 * 8192 if matrix else threads * 8 * 2) * work["iters"]
    require(work["flops"] == count, "arithmetic count mismatch")
    if evidence is None:
        return False
    field = "wmma_f16_f32" if matrix else "fma_f32"
    return evidence["counts"]["store"] > 0 and any(
        item[field] == (4 if matrix else 8) for item in evidence["loops"]
    )


def payload(work):
    """Separate payload from stores to keep a result observable and from index data."""
    key = work["key"]
    if key.startswith("kv_"):
        _, direction, n = key.split("_")
        size = 544 * int(n)
        require(
            direction in ("h2d", "d2h")
            and work["shader"] == "vkCmdCopyBuffer"
            and work["read"] == work["write"] == size,
            "invalid sweep transfer",
        )
        upload = direction == "h2d"
        return {
            "host_read_bytes": size if upload else 0,
            "host_write_bytes": 0 if upload else size,
            "device_read_bytes": 0 if upload else size,
            "device_write_bytes": size if upload else 0,
            "sink_write_bytes": 0,
            "device_id_bytes": 0,
            "host_mapping": "host-visible cached coherent GTT, CPU first-touch",
        }
    host = key.startswith("host_") or key == "dma_h2d"
    q8 = work["shader"] == "xp_rf_q8"
    if key.startswith("vram_"):
        counts = {"read": (1, 0), "write": (0, 1), "copy": (1, 1), "triad": (2, 1)}
        read, write = counts[key.split("_")[1]]
        size = work["footprint"]
        require(size == 256 << 20 and work["phases"] == 2, "wrong surface")
        require(
            work["read"] == read * size and work["write"] == write * size,
            "payload count",
        )
    if host or q8:
        require(work["read"] == 32768 * 4352, "Q8 payload size")
    return {
        "host_read_bytes": work["read"] if host else 0,
        "device_read_bytes": 0 if host else work["read"],
        "device_write_bytes": work["write"],
        "sink_write_bytes": work["sink"],
        "device_id_bytes": 32768 * 4 if q8 else 0,
        "host_mapping": "host-visible cached coherent GTT, CPU first-touch"
        if host
        else None,
    }


def describe(work):
    key = work["key"]
    path = {
        "xp_rf_fma": "fp32",
        "xp_rf_matrix": "fp16_fp32",
        "xp_rf_q8": "q8_payload",
        "xp_rf_dispatch": "u32",
        "xp_rf_stream": "fp32" if key == "vram_triad" else "u32",
        "vkCmdCopyBuffer": "bytes",
    }
    memory = (
        "mapped_to_device" if key.startswith("host_") or key == "dma_h2d" else "device"
    )
    if key.startswith("kv_"):
        memory = "mapped_to_device" if key.startswith("kv_h2d_") else "device_to_mapped"
    return {
        "schema": 1,
        "phase": "calibration",
        "family": key.split("_")[0],
        "run_id": "rf05." + key,
        "memory": memory,
        "format": path[work["shader"]],
        "tokens": None,
        "start_pos": None,
    }
