"""Small, self-contained SVGs. No browser, font or plotting library dependencies."""

import math
from collections import defaultdict
from html import escape

from work import BAND, NOMINAL

INK, MUTED, GRID = "#192f45", "#50697e", "#d9e3ea"
TEAL, NAVY, COPPER = "#007d76", "#3452a4", "#c65b1c"
ALERT = "#a22130"
PALETTE = (
    TEAL,
    NAVY,
    COPPER,
    "#8c3d89",
    "#8b6925",
    "#337aaf",
    "#556075",
    "#b92c44",
    "#630759",
    "#7d8626",
    "#104767",
)
WIDTH, HEIGHT = 1160, 770


class Svg:
    def __init__(self, title, caption):
        self.items = [
            (
                f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {HEIGHT}" '
                f'width="{WIDTH}" height="{HEIGHT}" role="img">'
            ),
            f"<title>{escape(title)}</title><desc>{escape(caption)}</desc>",
            '<rect width="100%" height="100%" fill="white"/>',
            '<g font-family="DejaVu Sans, sans-serif">',
        ]
        self.text(44, 49, title, 26, weight=700)
        self.text(45, 80, caption, 15, MUTED)

    def text(self, x, y, value, size=14, color=INK, anchor="start", weight=400):
        self.items.append(
            f'<text x="{x:.2f}" y="{y:.2f}" font-size="{size}" fill="{color}" '
            f'font-weight="{weight}" text-anchor="{anchor}">{escape(str(value))}</text>'
        )

    def line(self, x1, y1, x2, y2, color=GRID, weight=1, dash="none"):
        self.items.append(
            f'<line x1="{x1:.2f}" y1="{y1:.2f}" x2="{x2:.2f}" y2="{y2:.2f}" '
            f'stroke="{color}" stroke-width="{weight}" stroke-dasharray="{dash}"/>'
        )

    def dot(self, x, y, r, color, label="", hollow=False):
        fill = "white" if hollow else color
        self.items.append(
            f'<circle cx="{x:.2f}" cy="{y:.2f}" r="{r:.2f}" fill="{fill}" '
            f'stroke="{color}" stroke-width="1.8" opacity=".82">'
            f"<title>{escape(label)}</title></circle>"
        )

    def save(self, path):
        path.write_text("\n".join(self.items + ["</g></svg>", ""]), encoding="utf-8")


def choose(rows):
    # At equal length pick the first run in the manifest, independent of performance.
    if not rows:
        return []
    n = max(v["prompt_tokens"] for v in rows)
    return [v for v in rows if v["prompt_tokens"] == n]


def category(r):
    family = r["family"]
    if family in ("independent", "pair", "causal"):
        return "Sparse attention"
    if family.startswith("gdn_"):
        return "GDN " + family[4:]
    return {
        "score": "Indexer score",
        "mixer": "Mixer",
        "moe_gate_up": "Routed gate and up",
        "moe_down": "Routed down",
        "moe_shared": "Shared expert",
        "mtp": "MTP",
        "moe_route": "Router",
        "attn_projection": "Attention projections",
        "ple": "PLE",
    }.get(family, family)


def roof_plot(path, fmt, device, kernels, local):
    candidates = choose(kernels)
    rid = candidates[0]["run_id"] if candidates else "No dispatch samples"
    points = [
        v
        for v in candidates
        if v["run_id"] == rid
        and v["format"] == fmt
        and v.get("logical_flop_per_byte")
        and v.get("tflops")
        and v["memory"] == "device"
    ]
    label = "FP16 matrix products" if fmt == "fp16" else "FP32 vector arithmetic"
    g = Svg(
        label + "  /  roofline projections",
        f"{device}   ·   {rid}   ·   "
        "Timed dispatch intervals can include barriers and waits.",
    )
    lines = []
    if "7900 XTX" in device:
        lines.append(("Nominal", NOMINAL[fmt], MUTED, "7 5"))
    if fmt in local:
        lines.append(("Measured locally", local[fmt], TEAL, "none"))
    if not points or not lines:
        msg = (
            "No compatible dispatch timings with modeled bytes."
            if not points
            else "No compatible compute and memory references for this device."
        )
        g.text(48, 204, msg, 21, weight=600)
        g.text(
            48,
            241,
            "Use the timing profile and kernel summary for available evidence.",
            16,
            MUTED,
        )
        g.save(path)
        return
    xs = [v["logical_flop_per_byte"] for v in points] + [
        p / b for _, (p, b), _, _ in lines
    ]
    ys = [v["tflops"] for v in points] + [p / 1e12 for _, (p, _), _, _ in lines]
    lo = min(0, math.floor(math.log10(min(xs)) - 0.08))
    hi = max(3, math.ceil(math.log10(max(xs)) + 0.05))
    bottom = min(-1, math.floor(math.log10(min(ys)) - 0.08))
    top = max(2, math.ceil(math.log10(max(ys)) + 0.04))
    x0, x1, y0, y1 = 102, 825, 137, 606

    def x(v):
        return x0 + (math.log10(v) - lo) * (x1 - x0) / (hi - lo)

    def y(v):
        return y1 - (math.log10(v) - bottom) * (y1 - y0) / (top - bottom)

    g.text(x0, 119, "Executed work per interval  ·  TFLOP/s", 15, weight=600)
    for k in range(lo, hi + 1):
        a = x(10**k)
        g.line(a, y0, a, y1)
        g.text(a, y1 + 24, f"{10**k:g}", 14, MUTED, "middle")
        if k != hi:
            for minor in (2, 5):
                a = x(minor * 10**k)
                g.line(a, y0, a, y1, "#edf2f5")
    for k in range(bottom, top + 1):
        b = y(10**k)
        g.line(x0, b, x1, b)
        g.text(x0 - 11, b + 5, f"{10**k:g}", 14, MUTED, "end")
    g.text(
        (x0 + x1) / 2,
        664,
        "Modeled intensity  ·  FLOP per logical operand byte",
        15,
        anchor="middle",
        weight=600,
    )
    ty = y0 + 2
    for name, (p, b), color, dash in lines:
        peak = p / 1e12
        knee = p / b
        start = max(10**lo, 10**bottom * 1e12 / b)
        g.line(x(start), y(start * b / 1e12), x(knee), y(peak), color, 2.4, dash)
        g.line(x(knee), y(peak), x1, y(peak), color, 2.4, dash)
        g.line(853, ty - 4, 887, ty - 4, color, 2.4, dash)
        g.text(898, ty, name, 14, color, weight=600)
        g.text(855, ty + 22, f"{peak:.3g} TFLOP/s   ·   {b / 1e9:.3g} GB/s", 13, MUTED)
        ty += 62
    if fmt not in local:
        g.text(855, ty, "Local calibration unavailable", 13, MUTED)
        ty += 46
    cats = sorted(set(map(category, points)))
    colors = {k: PALETTE[i % len(PALETTE)] for i, k in enumerate(cats)}
    flagged = []
    for v in sorted(points, key=lambda a: -a["depth_gpu_share"]):
        i, perf, share = v["logical_flop_per_byte"], v["tflops"], v["depth_gpu_share"]
        tip = (
            f"{v['family']} · {v['role']} · band {v['depth']:,} · {v['variant']} · "
            f"{perf:.3g} TFLOP/s at {i:.3g} FLOP/B · {share:.2%} of sampled band"
        )
        if v.get("timing_warning"):
            tip += " · " + v["timing_warning"]
        if v["above_nominal_compute"] or v["above_nominal_logical_roof"]:
            flagged.append((x(i), y(perf)))
        g.dot(x(i), y(perf), 2 + 22 * math.sqrt(share), colors[category(v)], tip, True)
    for a, b in flagged:
        for dy in (-4, 4):
            g.line(a - 4, b - dy, a + 4, b + dy, ALERT, 1.8)
    for k, color in colors.items():
        g.dot(863, ty - 4, 5, color, hollow=True)
        g.text(880, ty, k, 14)
        ty += 23
    ty += 17
    g.text(853, ty, "Sampled GPU time per band", 13, MUTED)
    for idx, pct in enumerate((1, 10, 25)):
        a = 873 + 79 * idx
        g.dot(a, ty + 28, 2 + 22 * math.sqrt(pct / 100), INK, hollow=True)
        g.text(a + 16, ty + 33, str(pct) + "%", 13, MUTED)
    g.line(45, 680, 1114, 680)
    if flagged:
        count = sum(bool(v["above_nominal_compute"]) for v in points)
        message = (
            f"×  {len(flagged)} of {len(points)} points exceed the nominal roof. "
            f"{count} exceed peak compute. Check interval overlap and cache reuse."
        )
        g.text(45, 705, message, 14, ALERT, weight=700)
    else:
        g.text(
            45,
            705,
            "Command intervals can include work from adjacent dispatches.",
            14,
            weight=600,
        )
    g.text(
        45,
        729,
        "Open circles use modeled operands. External VRAM and PCIe bytes were not measured.",
        14,
    )
    g.text(
        45,
        751,
        "Mixed kernels count named arithmetic only. Host-fallback paths are omitted. Local lines use copy bandwidth.",
        14,
        MUTED,
    )
    g.save(path)


def depth_plot(path, device, rows):
    data = choose(rows)
    g = Svg(
        "Prefill by prompt depth",
        f"{device}   ·   Host intervals for whole chunks in "
        "16,384-token bands   ·   The last interval uses its actual length.",
    )
    if not data:
        g.text(48, 204, "No host chunk timings in this manifest.", 20)
        g.save(path)
        return
    series = defaultdict(list)
    first = {}
    for d in data:
        key = (d["mode"], d["stage"], d["ctx"])
        if first.setdefault(key, d["run_id"]) == d["run_id"] and len(first) <= 6:
            series[key].append(d)
    dmax = max(d["end_pos"] for d in data)
    x0, x1 = 112, 1104

    def x(t):
        return x0 + (x1 - x0) * t / dmax

    for j, ((mode, stage, _), ds) in enumerate(series.items()):
        xx = 46 + 363 * (j % 3)
        yy = 113 + 22 * (j // 3)
        g.line(xx, yy - 4, xx + 21, yy - 4, PALETTE[j], 3)
        g.text(xx + 30, yy, f"{ds[0]['run_id']}   ·   {mode} / {stage}", 13, weight=600)
    first_run = next(iter(series.values()))
    ring = next((d["ring_at"] for d in first_run if d["ring_at"] is not None), None)
    changes = {
        int(p) for d in first_run for p in d["switches"].split(",") if p and p != "0"
    }
    markers = {v: "Path switch" for v in changes if v == 131072}
    if ring:
        markers[ring] = "KV ring"
    for idx, (col, title) in enumerate(
        (
            ("interval_s", "Elapsed seconds per band"),
            ("interval_tps", "Tokens per second"),
        )
    ):
        y0, y1 = 185 + idx * 252, 374 + idx * 252
        g.text(x0, y0 - 14, title, 15, weight=600)
        high = max(v[col] for v in data)
        scale = 10 ** math.floor(math.log10(high / 4))
        step = math.ceil(high / 4 / scale * 1.04) * scale
        for k in range(5):
            y = y1 - (y1 - y0) * k / 4
            g.line(x0, y, x1, y)
            g.text(x0 - 15, y + 5, f"{step * k:,.4g}", 13, MUTED, "end")
        for j, (pos, desc) in enumerate(sorted(markers.items())):
            xp = x(pos)
            g.line(xp, y0, xp, y1, MUTED, 1, "3 4")
            if idx == 0:
                g.text(xp + 5, y0 + 17 + 17 * j, f"{desc} {pos:,}", 12, MUTED)
        for j, ds in enumerate(series.values()):
            prev = None
            for v in ds:
                a = x((v["start_pos"] + v["end_pos"]) / 2)
                b = y1 - (y1 - y0) * v[col] / (step * 4)
                partial = v["tokens"] != BAND
                if prev:
                    g.line(*prev, a, b, PALETTE[j], 2.4, "4 3" if partial else "none")
                tip = (
                    f"{v['run_id']} · [{v['start_pos']:,}, {v['end_pos']:,}) · "
                    f"{v['interval_s']:.3f}s · {v['interval_tps']:,.1f} tok/s"
                )
                g.dot(a, b, 4 if partial else 2.7, PALETTE[j], tip, partial)
                prev = (a, b)
    step = BAND * max(1, math.ceil(dmax / (BAND * 9)))
    for t in [*range(0, int(dmax * 0.94), step), dmax]:
        g.text(x(t), 652, f"{t:,}", 13, MUTED, "middle")
    g.text((x0 + x1) / 2, 681, "Prompt position", 15, anchor="middle", weight=600)
    g.line(45, 699, 1114, 699)
    g.text(
        45,
        724,
        "Points use band midpoints. Open circles mark partial bands. Intervals include gaps up to the next chunk.",
        14,
    )
    g.text(
        45,
        748,
        "First run per configuration at the longest traced prompt. Profiles include logging overhead.",
        14,
        MUTED,
    )
    g.save(path)


def render(out, device, kernels, depth, local):
    for fmt in ("fp16", "fp32"):
        roof_plot(out / f"roofline-{fmt}.svg", fmt, device, kernels, local)
    depth_plot(out / "prefill-depth.svg", device, depth)
