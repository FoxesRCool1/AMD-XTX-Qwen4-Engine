"""H13. Deterministic failure census from existing development records only."""

import argparse
import json
from collections import Counter, defaultdict
from pathlib import Path

from census_records import records


def share(n, d):
    return round(n / d, 6) if d else None


def summarize(runs):
    ends, roles, labels = Counter(), Counter(), Counter()
    resolved = Counter()
    by_tool = defaultdict(Counter)
    for run in runs:
        ends.update(run.ends)
        roles.update(run.roles)
        if run.grade is not None and run.ends.total() != 1:
            raise ValueError("grade requires one user-facing result")
        if run.grade is True:
            resolved.update(run.ends)
        for (tool, label), n in run.calls.items():
            by_tool[tool][label] += n
            labels[label] += n
    classified = sum(r.executed for r in runs)
    missed = sum(r.unobserved for r in runs)
    failed = sum(r.failed for r in runs)
    turns = ends.total()
    unfinished = turns - ends["answer"]
    bounds = [sum(r.rounds[i] for r in runs) for i in (0, 1)]
    if not (
        labels.total() == classified + labels["reused"]
        and classified == labels["ok"] + failed
        and 0 <= bounds[0] <= bounds[1] <= failed
    ):
        raise ValueError("unreconciled outcomes")
    return {
        "runs": sum(not r.unstarted for r in runs),
        "unstarted": sum(r.unstarted for r in runs),
        "histories": sum(r.starts is not None for r in runs),
        "tool_starts": sum(r.starts or 0 for r in runs),
        "executed": classified + missed,
        "classified": classified,
        "unobserved": missed,
        "outcomes": labels,
        "by_tool": by_tool,
        "failed": failed if classified or not missed else None,
        "failed_share": share(failed, classified),
        "failed_share_bounds": [
            share(failed, classified + missed),
            share(failed + missed, classified + missed),
        ]
        if classified + missed
        else None,
        "failed_rounds": bounds if classified or not missed else None,
        "turns": turns,
        "endings": ends,
        "role_endings": roles,
        "without_answer": unfinished,
        "without_answer_share": share(unfinished, turns),
        "graded": sum(r.grade is not None for r in runs),
        "resolved": resolved.total(),
        "resolved_endings": resolved,
        "resolved_without_answer": resolved.total() - resolved["answer"],
    }


def report(base):
    arms = defaultdict(list)
    budgets = defaultdict(list)
    for label, run in records(base):
        if label.startswith(("h12/original/", "h12/fixed/")):
            budgets[label].append(run)
            source, version, _, arm = label.split("/")
            label = f"{source}/{version}/{arm}"
        arms[label].append(run)
    return {
        "scope": "public development and training only",
        "total": summarize([run for group in arms.values() for run in group]),
        "arms": {label: summarize(group) for label, group in arms.items()},
        "h12_by_budget": {label: summarize(group) for label, group in budgets.items()},
    }


def fraction(n, d):
    return f"{n}/{d} ({100 * n / d:.1f}%)" if d else "—"


def interval(bounds):
    if bounds is None:
        return "—"
    low, high = bounds
    return str(low) if low == high else f"{low}–{high}"


def table(rows):
    yield "| Arm | Runs | Failed tools | Reused | Rounds with failures | No final answer | Resolved / graded | Resolved without answer |"
    yield "|---|---:|---:|---:|---:|---:|---:|---:|"
    for label, r in sorted(rows.items()):
        rounds = interval(r["failed_rounds"])
        failures = f"?/{r['executed']}" if r["unobserved"] else fraction(r["failed"], r["executed"])
        no_reply = fraction(r["without_answer"], r["turns"])
        reused = "—" if r["unobserved"] else r["outcomes"]["reused"]
        grades = f"{r['resolved']}/{r['graded']}" if r["graded"] else "—"
        partial = r["resolved_without_answer"] if r["graded"] else "—"
        yield f"| {label} | {r['runs']} | {failures} | {reused} | {rounds} | {no_reply} | {grades} | {partial} |"


def markdown(doc):
    total = doc["total"]
    yield "# H13 · Recorded development failures"
    yield ""
    yield f"The census covers **{total['runs']} runs**. Of {total['executed']:,} executed calls,"
    yield f"{total['classified']:,} retained outcomes. Failures affected **{fraction(total['failed'], total['classified'])}**"
    yield f"of those calls in **{interval(total['failed_rounds'])} rounds**."
    low, high = total["failed_share_bounds"]
    yield f"The {total['unobserved']} calls without outcomes put the full failure rate between {low:.1%} and {high:.1%}."
    yield ""
    yield f"**{fraction(total['without_answer'], total['turns'])}** user turns ended without a final answer."
    yield f"Of {total['resolved']} runs with externally passing work, **{total['resolved_without_answer']}** lacked a final answer."
    yield ""
    yield "See the [counting rules and reproduction commands](results.md#h13-failure-census)"
    yield "and [machine-readable counts](h13.json). Ranges bound the number of rounds"
    yield "with at least one failure. A question mark means only the call count survived."
    yield "A dash means no applicable denominator or unavailable telemetry."
    yield ""
    yield "## By tool"
    yield ""
    yield "Reused results are separate from executions. A nonzero check counts as"
    yield "a failed call even when the agent deliberately ran a failing test."
    yield ""
    yield "| Tool | Failed / executed | Reused | Version conflict | No unique match | Invalid arguments | Denied | Timeout | Nonzero exit |"
    yield "|---|---:|---:|---:|---:|---:|---:|---:|---:|"
    for name, counts in sorted(total["by_tool"].items()):
        n = counts.total() - counts["reused"]
        keys = (
            "reused",
            "version_conflict",
            "no_unique_match",
            "invalid_arguments",
            "denied",
            "timeout",
            "nonzero_exit",
        )
        cells = " | ".join(str(counts[k]) for k in keys)
        yield f"| `{name}` | {fraction(n - counts['ok'], n)} | {cells} |"
    yield ""
    yield "## User turn endings"
    yield ""
    yield "| Ending | Turns | Externally resolved |"
    yield "|---|---:|---:|"
    for reason, n in sorted(total["endings"].items()):
        text = reason.replace("rejected:", "Swarm rejected · ").replace("_", " ")
        yield f"| {text} | {n} | {total['resolved_endings'][reason]} |"
    yield ""
    yield "## By arm"
    yield ""
    yield from table(doc["arms"])
    yield ""
    yield "## H12 split by budget"
    yield ""
    yield "These are the same H12 attempts broken down by time or token limit."
    yield ""
    yield from table(doc["h12_by_budget"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--markdown", action="store_true")
    args = parser.parse_args()
    doc = report(Path(__file__).resolve().parents[2])
    if args.markdown:
        print("\n".join(markdown(doc)))
    else:
        print(json.dumps(doc, indent=2, sort_keys=True, allow_nan=False))
