"""Render the decision and per-arm tables without rerunning the benchmark."""

import json

from probe4 import TARGETS
from probe4_validate import SCORE, TEXT

MIB = 1 << 20


def render(report, out):
    out.mkdir(exist_ok=False)
    (out / "decision.json").write_text(
        json.dumps(report, indent=2, allow_nan=False) + "\n"
    )
    synthetic = report["source"] != "local-xtx"
    title = (
        "Synthetic validation only"
        if synthetic
        else "RX 7900 XTX · four private choices"
    )
    status = report["status"]
    control = report["control_status"]
    strict = report["strict_status"]
    targets = {
        name: c for name, c in report["cells"].items() if name.split("/")[1] in TARGETS
    }
    isolation = []
    for name, c in targets.items():
        if "post_release" not in c:
            continue
        post = c["post_release"]
        isolation.append(
            [
                name,
                c["max_replay"],
                c["max_delta"],
                post["buffers"],
                post["bytes"],
                round(c["max_gap_ns"] / 1e6, 3),
                c["all_correct"],
                c.get("before_tool_end", "—"),
            ]
        )
    fields = [
        "Block / arm",
        "Replayed",
        "Score delta",
        "Buffers",
        "Bytes after release",
        "Max sample gap ms",
        "All four correct",
        "Inside check",
    ]
    audit_table = "<tr>" + "".join(f"<th>{label}</th>" for label in fields) + "</tr>"
    audit_table += "".join(
        "<tr>" + "".join(f"<td>{item}</td>" for item in row) + "</tr>"
        for row in isolation
    )
    intro = (
        "Qwen4-35B-A3B UD-IQ4_XS · 131,072 occupied positions · Q8 · MTP2 · 128 tokens per variant"
        if not synthetic
        else "Generated fixture data. No hardware evidence."
    )
    legend = (
        "Only shared and during have both limits. Each needs 100 measured groups below 300 ms and "
        "200 MiB, plus five separate warm-ups. Invalid text includes cutoffs. Main times include "
        "the controller's check setup. The benchmark uses a private worker with a CLI replay."
    )
    md = [
        f"# {title}",
        "",
        intro,
        "",
        f"**Score gate {status} · text controls {control} · strict decision {strict}**",
        "",
        legend,
        "",
        "|Block / arm|State|Groups|p50 ms|p95 ms|p99 ms|Max ms|Peak MiB|Under both|Correct choices|Invalid|",
        "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    table = []
    turns = []

    def bar(value, limit):
        if value is None:
            return "—"
        color = "over" if value >= limit else "in"
        return f'<div class="bar {color}"><i style="width:{min(100, 50 * value / limit):.2f}%"></i><b>{value:.2f}</b></div>'

    for name, c in report["cells"].items():
        arm = name.split("/")[1]
        kind = "text" if arm in TEXT else "score" if arm in SCORE else "control"
        values = [
            c[k] / 1e6 if k in c else None
            for k in ("p50_ns", "p95_ns", "p99_ns", "max_ns")
        ]
        peak = c["peak_bytes"] / MIB if "peak_bytes" in c else None
        stats = ["—" if x is None else f"{x:.3f}" for x in [*values, peak]]
        entries = [
            name,
            c["status"],
            c["groups"],
            *stats,
            c.get("timely", "—"),
            c.get("correct", "—"),
            c.get("invalid", "—"),
        ]
        md.append("|" + "|".join(map(str, entries)) + "|")
        table.append(
            f"<tr><th>{name}<small>{kind}</small></th><td>{c['status']}</td><td>{c['groups']}</td>"
            f"<td>{stats[0]}</td><td>{stats[1]}</td><td>{stats[2]}</td><td>{bar(values[-1], 300)}</td>"
            f"<td>{bar(peak, 200)}</td><td>{entries[-3]}</td><td>{entries[-2]}</td><td>{entries[-1]}</td></tr>"
        )
        turns.append(
            f"<tr><th>{name}</th><td>{c.get('to_main_p50_ms', '—')}</td>"
            f"<td>{c.get('after_tool_p95_ms', '—')}</td><td>{c.get('turn_p50_ms', '—')}</td>"
            f"<td>{c.get('before_tool_end', '—')}</td></tr>"
        )
    md += [
        "",
        "## Isolation and choice behavior",
        "",
        "The following counts use whole groups. Flip compares R with F, stability compares R with P and order compares the called function in R and S. Main start means dispatch of the next continuation. It excludes generation of its first token.",
        "",
        "|Block / arm|Max replay|Max score delta|All four correct|Flip|Stable|Order preserved|Finished inside check|Main dispatch p50 ms|",
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for name, c in report["cells"].items():
        if "behavior" in c:
            v = c["behavior"]
            md.append(
                f"|{name}|{c['max_replay']}|{c.get('max_delta', '—')}|{c['all_correct']}|{v['flip']}|{v['stable']}|{v['order']}|{c.get('before_tool_end', '—')}|{c['to_main_p50_ms']}|"
            )
    md += [
        "",
        "## Paired turn differences",
        "",
        (
            "Positive values mean the second arm took less time. "
            "The 95% bootstrap intervals resample complete synthetic cases. No product quality conclusion follows."
        ),
        "",
    ]
    for k, v in report["comparisons"].items():
        md.append(
            f"- {k} averaged {v['mean_turn_ms']:.2f} ms with interval {v['case_bootstrap_95_ms']} ms."
        )
    md += [
        "",
        "## Resources after release",
        "",
        "|" + "|".join(fields) + "|",
        "|---|---:|---:|---:|---:|---:|---:|---:|",
        *["|" + "|".join(map(str, row)) + "|" for row in isolation],
        "",
        f"{len(report['errors'])} data validation issues. See decision.json for validation details, control status and warm-up times.",
    ]
    (out / "summary.md").write_text("\n".join(md) + "\n")
    style = """
    body{margin:0 auto;max-width:1250px;background:#f6f5f2;color:#182527;font:16px/1.5 system-ui;padding:4vw}
    h1{font-size:clamp(25px,4vw,48px);letter-spacing:-.04em;margin:.2em 0}
    p{max-width:90ch}section{overflow:auto;background:white;border:1px solid #d5dad9;border-radius:8px}
    table{width:100%;border-collapse:collapse;font:14px/1.4 system-ui;font-variant-numeric:tabular-nums}
    th,td{padding:9px;text-align:right;border-bottom:1px solid #edf1ef;white-space:nowrap}
    th:first-child{text-align:left}thead{background:#e8eeed}small{display:block;color:#56706c;font-weight:400}
    .bar{position:relative;min-width:110px}.bar i{position:absolute;inset:0 auto 0 0;background:#bde8df}
    .bar.over i{background:#ffc9bf}.bar b{position:relative}.bar:after{position:absolute;inset:0 50% 0 auto;content:"";border-right:1px dashed #98263f}
    strong{color:#992037}summary{cursor:pointer;padding:1em 0;font-weight:600}tr:hover{background:#f4f9fa}
    """
    page = f"""<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
    <title>{title}</title><style>{style}</style><main><strong>CRIMSON / PROBE4</strong>
    <h1>{title}</h1><p>{intro}</p><h2>Score gate {status} · text controls {control} · strict decision {strict}</h2><p>{legend}</p>
    <p>Dashed lines mark 300 ms and 200 MiB. Correct and invalid count individual choices out of four per group.</p>
    <section><table><thead><tr><th>Block / arm</th><th>State</th><th>n</th><th>p50 ms</th><th>p95 ms</th>
    <th>p99 ms</th><th>Max ms</th><th>Peak MiB</th><th>Under both</th><th>Correct</th><th>Invalid</th></tr></thead>
    <tbody>{"".join(table)}</tbody></table></section>
    <details open><summary>Main continuation and check window</summary><section><table><thead><tr><th>Block / arm</th>
    <th>To next main request · p50 ms</th><th>Tool end to main · p95 ms</th><th>Turn · p50 ms</th>
    <th>Finished inside check</th></tr></thead><tbody>{"".join(turns)}</tbody></table></section></details>
    <details open><summary>Isolation, memory and complete answers</summary><section><table>{audit_table}</table></section>
    <p>Memory after release counts live allocator buffers. Whole-card sampling includes other processes. The score delta compares every label against a full readback. A correct group requires all four semantic answers.</p></details>
    <p>{len(report["errors"])} data validation issues. <a href="decision.json">Decision and diagnostic details</a></p>
    </main></html>"""
    (out / "index.html").write_text(page)
