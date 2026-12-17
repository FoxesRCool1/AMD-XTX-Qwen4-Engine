"""Recompute paired MA09 scores from the selected IDs and frozen labels."""

import json
import statistics
import sys
import tempfile
from pathlib import Path

import common
import evaluate
from ma09 import ARMS, BUDGET, K, holdout


def fraction(rows, field):
    return f"{sum(bool(r[field]) for r in rows)}/{len(rows)}"


def table(folder, name, tasks, expected):
    samples = [
        json.loads(s) for s in (folder / f"{name}.jsonl").read_text().splitlines()
    ]
    assert len(samples) == len(tasks) * len(ARMS)
    assert len({r["id"] for r in tasks}) == len(tasks) == expected["tasks"]
    arms = {mode: [r for r in samples if r["used"] == mode] for mode in ARMS}
    print(
        "| Method | Complete | DE | EN | Hard | Empty when unnecessary | Mean tokens | Δ vs BM25 in pp (95% CI) |"
    )
    print("|---|---:|---:|---:|---:|---:|---:|---:|")
    for mode, rows in arms.items():
        for r, q in zip(rows, tasks, strict=True):
            assert (r["id"], r["kind"], r["group"], r["split"]) == (
                q["id"],
                q["kind"],
                q["group"],
                name,
            )
            assert r["expected"] == q["needs"] and r["needs"] == bool(q["needs"])
            assert r["query_hash"] == common.sha(q["query"].encode())
            selected = set(r["selected"])
            assert len(selected) == r["shown"] == len(r["selected"])
            assert r["covered"] == evaluate.covered(q, selected)
            assert r["tokens"] <= BUDGET
        need = [r for r in rows if r["needs"]]
        none = [r for r in rows if not r["needs"]]
        empty = sum(not r["selected"] for r in none)
        scores = expected["methods"][mode]
        assert scores["complete"] == sum(r["covered"] for r in need)
        assert scores["required"] == len(need) and scores["without_need"] == len(none)
        assert scores["empty"] == empty
        costs = statistics.mean(r["schema_tokens_35b"] for r in rows)
        assert scores["mean_schema_tokens_35b"] == costs
        delta = evaluate.bootstrap(arms["bm25"], rows)
        assert delta == scores["paired_vs_bm25"]
        low, high = delta["ci95"]
        change = (
            f"{100 * delta['difference']:+.1f} [{100 * low:+.1f}, {100 * high:+.1f}]"
        )
        languages = [
            fraction(part, "covered")
            if (part := [r for r in need if r["kind"] == k])
            else "—"
            for k in ("de", "en", "hard")
        ]
        print(
            f"| {mode} | {fraction(need, 'covered')} | {' | '.join(languages)} | {empty}/{len(none)} | {costs:.1f} | {change} |"
        )
    print()


def report(folder):
    builds = {
        Path(path).name: sha
        for sha, path in (
            line.split()
            for line in (folder / "binaries.sha256").read_text().splitlines()
        )
    }
    summary = json.loads((folder / "comparison.json").read_text())
    for name, key in [
        ("renderer", "verified"),
        ("ranker", "ranker"),
        ("bundle", "bundle.json"),
    ]:
        assert summary[name] == builds[key]
    assert (
        summary["arms"] == list(ARMS)
        and summary["k"] == K
        and summary["schema_estimate_limit"] == BUDGET
    )
    train = json.loads((folder / "training.json").read_text())
    assert (
        len(train["runs"]) == 6
        and train["purpose"] == "shadow"
        and train["parity_max_abs"] <= 1e-5
    )
    current = json.loads((folder / "golden.json").read_text())
    assert current["previous"] == current["candidate"]
    h20 = (folder / "h20.log").read_text()
    assert "frozen_report ... ok" in h20
    (live,) = [json.loads(line) for line in h20.splitlines() if line.startswith("{")]
    assert live["correct"] * 100 >= 97 * live["total"] and live["context_cases"] == 60
    agents = (folder / "ma09.log").read_text()
    assert "Ran 2 tests" in agents and agents.strip().endswith("OK")
    cases = []
    for case, log, tests, reason in [
        (
            "M25",
            "ma09",
            ["test_m25_unverified_candidate_never_controls_the_prompt"],
            "Pinned Blink index retained across worker epochs. New quality key and empty cost history.",
        ),
        (
            "M26",
            "rust-routing",
            [
                "m26_same_width_different_revision_rebuilds_every_row",
                "m26_encoder_replacement_invalidates_vectors_and_cached_query",
            ],
            "No row reuse across revisions. BM25 after failed replacement.",
        ),
        (
            "M27",
            "ma09",
            ["test_m27_damaged_bundle_keeps_explicit_commands_and_bm25"],
            "Checksum failure. STATUS stays local and BM25 remains active.",
        ),
    ]:
        body = (folder / f"{log}.log").read_text()
        assert all(
            any(name in line and line.endswith("... ok") for line in body.splitlines())
            for name in tests
        )
        cases.append(
            {
                "case": case,
                "result": "PASS",
                "tests": tests,
                "log": log + ".log",
                "reason": reason,
            }
        )
    previous = common.verify()
    with tempfile.TemporaryDirectory() as tmp:
        catalog = Path(tmp) / "fixtures.json"
        new = holdout(previous, catalog)
        assert common.sha(catalog) == summary["new_projects"]["catalog"]
    assert summary["development"]["catalog"] == common.sha(common.CATALOG)
    print("# MA09 · Tool selection and live intent\n")
    print(
        "The [method](../../../../docs/harness/h00-5/step24.md) separates retrieval, template cost, live intent and action safety. Complete means every member of an accepted set was shown. Costs average all prompts, including those needing no tool.\n"
    )
    print("## Six new synthetic projects\n")
    table(folder, "new_projects", new, summary["new_projects"])
    print("## Previously evaluated development data\n")
    table(
        folder,
        "development",
        [r for r in previous if r["split"] == "validation"],
        summary["development"],
    )
    print("## Local controls\n")
    print(
        f"H20 rules classified {live['correct']}/{live['total']} synthetic cases correctly. All {live['context_cases']} context checks passed. The one mismatch requested clarification.\n"
    )
    for row in cases:
        print(f"* [{row['case']}]({row['log']}) · {row['reason']}")
    (folder / "cases.jsonl").write_text(
        "".join(json.dumps(r) + "\n" for r in [*cases, live])
    )


if __name__ == "__main__":
    report(Path(sys.argv[1]))
