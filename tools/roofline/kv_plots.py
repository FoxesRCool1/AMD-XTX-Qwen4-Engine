"""Small SVG reports. Aggregate only disjoint, measured detail intervals."""

import csv
import math
from collections import Counter, defaultdict
from statistics import median

from kv_analysis import category
from kv_trace import require
from plots import ALERT, INK, MUTED, NAVY, PALETTE, TEAL, Svg


def depth(out):
    series = defaultdict(list)
    with (out / "depth.csv").open() as f:
        for r in csv.DictReader(f):
            if r["mode"] == "depth" and r["view"] == "batch" and r["pages"] == "280":
                series[r["work"], int(r["start"])].append(float(r["host_s"]))
    g = Svg(
        "500k   /   Batchdauer nach Position",
        "RX 7900 XTX   ·   280 Seiten   ·   8.192 Positionen je Batch   ·   Hostzeit einschließlich GPU-Wartezeit",
    )
    ytop = math.ceil(max(map(median, series.values())) * 4) / 4
    x = lambda i: 105 + 12 * i
    y = lambda s: 620 - 480 * s / ytop
    for i in range(6):
        val = ytop * i / 5
        g.line(98, y(val), 835, y(val))
        g.text(82, y(val) + 4, f"{val:.2f}", 14, MUTED, "end")
    g.text(50, 119, "Sekunden", 15, INK)
    for i in range(0, 61, 10):
        g.text(x(i), 650, f"{i * 8192:,}", 13, MUTED, "middle")
    g.text(465, 684, "Erste Position im vollen Batch", 15, INK, "middle")
    g.text(885, 153, "Letzte 287 Positionen", 15, INK, weight=700)
    g.text(885, 178, "ab 499.712", 14, MUTED)
    for j, (w, color) in enumerate((("rf", TEAL), ("code", NAVY))):
        vals = [median(series[w, i * 8192]) for i in range(62)]
        for i, v in enumerate(vals[:-1]):
            if i:
                g.line(x(i - 1), y(vals[i - 1]), x(i), y(v), color, 2)
            g.dot(x(i), y(v), 3, color, f"{w} · {i * 8192} · {v:.5f} s", j == 1)
        g.text(
            885, 222 + j * 38, f"{w.upper()}    {vals[-1]:.4f} s", 18, color, weight=700
        )
        g.text(885, 348 + j * 61, w.upper(), 15, color, weight=700)
        g.text(885, 370 + j * 61, f"{499999 / sum(vals):,.0f} Positionen/s", 15, INK)
    g.text(885, 315, "Alle 62 Batchspannen", 15, INK, weight=700)
    g.text(
        51,
        729,
        "Der Teilbatch steht separat. Die Rate umfasst alle Batches. Pausen dazwischen, Handoff und Decode sind ausgenommen.",
        14,
        MUTED,
    )
    g.save(out / "prefill-depth.svg")


def points(rows, fmt):
    totals = defaultdict(Counter)
    for r in rows:
        if r["format"] != fmt or not r["logical_flop_per_byte"]:
            continue
        key = (
            r["work"],
            r["start"],
            category(r["phase"]),
            r["phase"],
            r["role"],
            r["shader"],
            r["spec"],
            r["mnk"],
        )
        totals[key].update(
            {
                "f": r["executed_flops"],
                "b": r["logical_read_bytes"] + r["logical_write_bytes"],
                "ns": r["gpu_ns"],
            }
        )
    return [
        (k, v["f"] / v["b"], v["f"] / v["ns"] / 1000, v["ns"] / 1e9)
        for k, v in totals.items()
    ]


def roofline(path, rows, fmt, limits):
    pts = points(rows, fmt)
    require(pts, "no arithmetic samples")
    peak = limits[fmt] / 1e12
    bw = limits["copy"] / 1e9
    knee = peak * 1000 / bw
    g = Svg(
        f"{fmt.upper()}   /   Gemessene Rechenleistung und Modellwerte",
        "RX 7900 XTX   ·   lokale Gewichte   ·   Zeitmarken je Dispatch   ·   Punktfläche nach gemessener Dauer",
    )
    left = min(-1, math.floor(math.log10(min(i for _, i, _, _ in pts)) - 0.1))
    right = max(3, math.ceil(math.log10(max(i for _, i, _, _ in pts)) + 0.1))
    low = min(-1, math.floor(math.log10(min(p for _, _, p, _ in pts)) - 0.1))
    high = max(2, math.ceil(math.log10(max(peak, max(p for _, _, p, _ in pts))) + 0.1))

    def x(i):
        return 105 + 700 * (math.log10(i) - left) / (right - left)

    def y(p):
        return 590 - 440 * (math.log10(p) - low) / (high - low)

    for i in range(left, right + 1):
        a = x(10**i)
        g.line(a, 150, a, 590)
        g.text(a, 614, f"{10**i:g}", 14, MUTED, "middle")
    for j in range(low, high + 1):
        b = y(10**j)
        g.line(105, b, 805, b)
        g.text(88, b + 5, f"{10**j:g}", 14, MUTED, "end")
    g.text(50, 125, "TFLOP/s", 15)
    g.text(447, 649, "Ausgeführte FLOP je logischem Byte", 15, INK, "middle")
    first = max(10**left, 10**low * 1000 / bw)
    g.line(x(first), y(first * bw / 1000), x(knee), y(peak), INK, 2)
    g.line(x(knee), y(peak), 805, y(peak), INK, 2)
    names = sorted({k[2] for k, _, _, _ in pts})
    colors = dict(zip(names, PALETTE[: len(names)], strict=True))
    largest = max(t for *_, t in pts)
    for k, i, p, t in sorted(pts, key=lambda v: -v[-1]):
        text = (
            f"{k[0]} · {k[1]} · {k[3]} · {k[4]} · {p:.3g} TFLOP/s · {t * 1000:.3g} ms"
        )
        a, b = x(i), y(p)
        g.dot(a, b, max(1.6, 18 * math.sqrt(t / largest)), colors[k[2]], text, True)
        if p > peak:
            g.line(a - 3, b - 3, a + 3, b + 3, ALERT, 2)
            g.line(a + 3, b - 3, a - 3, b + 3, ALERT, 2)
    g.text(852, 155, "Lokale Messgrenzen", 16, INK, weight=700)
    g.text(852, 189, f"{peak:.2f} TFLOP/s", 20, TEAL, weight=700)
    g.text(852, 217, f"{bw:.1f} GB/s  ·  Kopie", 16, TEAL)
    g.text(852, 249, f"Knick bei {knee:.1f} FLOP/B", 14, MUTED)
    for j, name in enumerate(names):
        g.dot(861, 310 + 31 * j, 5, colors[name], hollow=True)
        g.text(881, 315 + 31 * j, name, 15)
    g.text(852, 533, "Größter Punkt", 14, MUTED)
    g.text(852, 559, f"{largest * 1000:.1f} ms", 19, INK, weight=700)
    g.text(
        52,
        690,
        "Kreuze markieren Werte über der lokalen Rechenlinie. Zeitmarken können Arbeit benachbarter Dispatches enthalten.",
        14,
        ALERT,
    )
    g.text(
        52,
        719,
        "Je Workload, Batch, Phase und Variante über Schichten und Wiederholungen summiert. Externe VRAM- und PCIe-Bytes sind unbekannt.",
        14,
        MUTED,
    )
    g.save(path)
