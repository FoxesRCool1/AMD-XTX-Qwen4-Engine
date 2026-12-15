"""Generate reviewable, aggregate-only development tables from immutable local observations."""

from pathlib import Path

from common import RUNS, load, write


def row(*values):
    return "| " + " | ".join(str(x) for x in values) + " |"


def table(headers):
    return ["", row(*headers), row(*["---"] * len(headers))]


def interval(values):
    return "—" if values is None else " to ".join(f"{100 * x:+.1f}" for x in values)


def comparisons(root, split):
    result = load(root / f"evaluation-{split}.json")
    arms = result["arms"]
    n = result["complete_pairs"]
    if not n:
        return [f"### {split.capitalize()}", "", "No complete pairs."]
    base = arms["high"]
    lines = [
        f"### {split.capitalize()}",
        "",
        f"{n} paired task-seeds, {base['task_families']} tasks and {base['groups']} repositories.",
    ]
    lines += table(
        [
            "Policy",
            "Strict",
            "Resolved",
            "W/L/B/N",
            "95% Δ pp",
            "Drop one pp",
            "Capped s",
            "Generated",
            "Capped tokens",
            "Wall s",
            "Grade s",
            "Strict/h",
            "Regressions",
            "Incomplete",
        ]
    )
    for name in sorted(arms, key=lambda k: (k not in ("high", "low", "off", "xhigh"), k)):
        if split in ("train", "dev") and name.startswith("upstream-"):
            continue
        r = arms[name]
        lines.append(
            row(
                name,
                r["success"],
                r["resolved"],
                "/".join(str(r[k]) for k in ("wins", "losses", "both", "neither")),
                interval(r["interval"]),
                interval(r.get("leave_one_group_out")),
                f"{r['capped_s']:.1f}",
                r["tokens"],
                r["capped_tokens"],
                f"{r['wall_s']:.1f}",
                f"{r['grading_s']:.1f}",
                f"{r['per_active_hour']:.2f}",
                r["regressions"],
                r["model_failures"],
            )
        )
    if split in ("calibration", "validation"):
        lines += table(
            ["Model", "Brier", "Log loss", "Selections", "0–.2", ".2–.4", ".4–.6", ".6–.8", ".8–1"]
        )
        for name, c in result["calibration"].items():
            if name.startswith("upstream-"):
                c = result["upstream_calibration"][name]
            counts = arms[name]["selections"]
            bins = [
                f"{v['n']} × {v['predicted']:.3f} → {v['observed']:.3f}" if v["n"] else "0"
                for v in c["bins"]
            ]
            lines.append(
                row(
                    name,
                    f"{c['brier']:.5f}",
                    f"{c['logloss']:.5f}",
                    ", ".join(f"{v} {a}" for a, v in counts.items()),
                    *bins,
                )
            )
    return lines


def reliability(root):
    # Fixed plot bounds and radius encode support. Empty bins have no point.
    panels = [
        ("calibration", load(root / "evaluation-calibration.json")),
        ("validation", load(root / "evaluation-validation.json")),
    ]
    svg = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="740" height="418" viewBox="0 0 740 418">',
        '<rect width="100%" height="100%" fill="white"/>',
        '<g font-family="sans-serif" font-size="12" fill="#19273a">',
    ]
    for i, (name, record) in enumerate(panels):
        left = 60 + 365 * i
        svg.append(
            f'<text x="{left}" y="22" font-size="16" font-weight="600">{name.capitalize()}</text>'
        )
        for j in range(6):
            x = left + 56 * j
            y = 320 - 56 * j
            svg.extend(
                [
                    f'<path d="M {x} 40 V320 M {left} {y} h280" stroke="#d3d9e3"/>',
                    f'<text x="{x}" y="339" text-anchor="middle">{j * 0.2:.1f}</text>',
                    f'<text x="{left - 8}" y="{y + 4}" text-anchor="end">{j * 0.2:.1f}</text>',
                ]
            )
        svg.append(f'<path d="M{left} 320 l280 -280" stroke="#657384" stroke-dasharray="4 4"/>')
        for k, (m, col) in enumerate(
            [("ngram", "#7c3aed"), ("blink-linear", "#14795a"), ("blink-mlp", "#be4718")]
        ):
            if i == 0:
                x = 155 + 150 * k
                svg.append(
                    f'<circle cx="{x}" cy="393" r="5" fill="{col}"/><text x="{x + 11}" y="397">{m}</text>'
                )
            for b in record["calibration"][m]["bins"]:
                if b["n"]:
                    radius = (b["n"] ** 0.5) * (2 if k == 0 else 1.15)
                    svg.append(
                        f'<circle cx="{left + 280 * b["predicted"]}" cy="{320 - 280 * b["observed"]}" r="{radius}" opacity=".82" fill="{col}"><title>{m}, n={b["n"]}</title></circle>'
                    )
        svg.append(f'<text x="{left + 140}" y="360" text-anchor="middle">Predicted probability</text>')
    svg.append(
        '<text transform="translate(13 180) rotate(-90)" text-anchor="middle">Observed strict success rate</text></g></svg>'
    )
    return "\n".join(svg)


def cpu():
    lines = [
        "",
        "## CPU controller measurements",
        "",
        "Each process loaded one model, used one bounded worker and was pinned to one or two logical CPUs. Length is the number of repeated test words, also verified as the Blink token count. N-grams use the same text without WordPiece. Each row has 100 warmups and 1,000 timed calls. CPU seconds cover the entire child process. Peak and increment use the Rust process high-water mark and initial RSS.",
    ]
    for name in ("", "parallel"):
        lines += [
            "",
            "### " + ("During a four-job CPU build, interim weights" if name else "Final pilot weights"),
        ]
        lines += table(
            [
                "Head",
                "CPUs",
                "Length",
                "Load ms",
                "p50 ms",
                "p95 ms",
                "p99 ms",
                "CPU s",
                "Peak MiB",
                "Added MiB",
            ]
        )
        for path in sorted((RUNS / "bench" / name).glob("*-[12].json")):
            for r in load(path):
                lines.append(
                    row(
                        path.stem[:-2],
                        r["threads"],
                        r["n"],
                        f"{r['startup_ms']:.2f}",
                        *(f"{r[k]:.5f}" for k in ("p50_ms", "p95_ms", "p99_ms", "cpu_s")),
                        f"{r['peak_mib']:.2f}",
                        f"{r['extra_peak_mib']:.2f}",
                    )
                )
    return lines


def main():
    lines = [
        "# Decision controller measurements",
        "",
        "Only development data appear here. The held-out repositories are the validation split. Train and pooled dev results include fitted tasks. Compare policies on exactly the same complete task-seeds within a table. Each action received 180 seconds and 8,192 generated tokens, including thinking. Strict success requires a nonempty patch, upstream resolution and a completed final answer.",
        "",
        "W/L/B/N counts wins, losses, shared successes and shared failures against high. Intervals use 10,000 paired repository resamples with seed 407. The sensitivity column drops each repository in turn. Both columns use percentage points. A dash means no estimate. The two-group calibration and validation splits are too small for a release decision. Repeated seeds are dependent. Oracle chooses a successful action after grading and breaks ties by arm order.",
        "",
        "Capped seconds are the mean time to a verified solution. Capped tokens charge the full token budget for failures. Generated counts use completed stream usage records. The last interrupted stream can be missing. Wall and grade are sums. Strict/h divides successes by hours of active assignments, including tools. Regressions count failed upstream pass-to-pass checks across attempts. Incomplete counts all stops other than complete. Offline policies do not include routing time.",
        "",
        "Reliability bins show count × mean prediction → empirical frequency across observed arms. Scores use strict completion except for upstream-prefixed probability models, which target raw resolution. The policy comparison always uses strict completion. The MLP without a suffix uses seed 11. External R5 labels are indirect proxies. Server default is a verified template proxy for high.",
        "",
        "![Pilot reliability by repository split](reliability.svg)",
        "",
        "The diagonal marks perfect calibration. Larger circles within each series have more observations. N-gram circles use a wider marker so both nearly coincident linear series remain visible.",
    ]
    for plan in ("pilot", "four"):
        root = RUNS / plan
        if not (root / "evaluation-validation.json").exists():
            continue
        lines += [
            "",
            "## "
            + (
                "Three-arm pilot"
                if plan == "pilot"
                else "Four-arm analysis with separate xhigh collection"
            ),
        ]
        for split in ("validation", "calibration", "train", "dev"):
            lines += [""] + comparisons(root, split)
    lines += cpu()
    write(Path("docs/decision/measurements.md"), ("\n".join(lines) + "\n").encode())
    write(Path("docs/decision/reliability.svg"), reliability(RUNS / "pilot").encode())


if __name__ == "__main__":
    main()
