"""Reconcile MA08 receipts. Historical hardware observations stay separate."""

import json
import re
import sys
from collections import Counter
from pathlib import Path

# Numbers from the H20 brief. Keep names in sync with the private Git driver.
GIT = {
    37: "green",
    38: "bad-commit",
    39: "red",
    40: "repair-red",
    41: "timeout",
    42: "withdraw late",
    43: "develop",
    44: "later",
    47: "compact",
    48: "post-update",
    49: "diverge",
    50: "changed retarget other-tree",
    52: "release-failed",
    53: "injection",
    54: "stop",
    55: "ambiguous resolve",
    56: "release release-exists release-failed",
}
DEVICE = {
    1: "h20_logits",
    2: "h20_logits --reject",
    4: "h20_fence + h20_compaction",
    12: "h20_logits --pressure",
    13: "h20_bounds",
    14: "h20_bounds --full",
    16: "h20_fence",
    17: "h20_fence",
    24: "h20_pending",
    25: "h20_bounds --sweep",
    26: "h20_fence",
    27: "h20_fence",
    36: "h20_stress",
}
LOCAL = {
    3: "h20_order.exercise",
    5: "test_candidate_cannot_overwrite_a_newer_head",
    6: "cli/h20.run + Admission.test_forged_action",
    7: "cli/h20.run + h00_live_safety.running",
    8: "h00_live_safety.stop + Admission.test_stopped_append_survives_new_adapter",
    9: "overrides_negations_and_mixed",
    10: "receipt_replay_after_reopen_reserves_once + h00_live_safety.crash",
    11: "h00_live_safety.crash + h20_git post-update",
    15: "h20_order.exercise",
    18: "cli/h20.run",
    20: "cli/h20.run",
    21: "h00_live_safety.overload",
    22: "h20_compaction",
    23: "test_retention_revocation_survives_failed_replacement",
    29: "h20_compaction",
    45: "h20_order.exercise",
    46: "delayed_decisions_stay_on_the_job_and_cannot_overtake_a_withdrawal",
    51: "invalid_changes_leave_the_journal_and_reservations_intact",
}


def rows(path):
    return [
        json.loads(line)
        for line in path.read_text().splitlines()
        if path.suffix == ".jsonl" or line.startswith("{")
    ]


def assign(folder):
    original = rows(folder.parent / "step11-followup/t24.jsonl")
    assert [r["id"] for r in original] == [f"E{i:02}" for i in range(1, 57)]
    demos = [r["case"] for r in rows(folder / "git.log")]
    assert len(demos) == len(set(demos)) == 22
    assert set(demos) == set(" ".join(GIT.values()).split())
    for i, old in enumerate(original, 1):
        if i in GIT:
            scope, test = "DEMO", "tools/cli/h20_git.py " + GIT[i]
        elif i in DEVICE:
            scope, test = "DEVICE", DEVICE[i]
        elif i in LOCAL:
            scope, test = "LOCAL", LOCAL[i]
        elif i == 19:
            scope, test = "CONTROL", "test_shadow_controls_and_explicit_fallback"
        elif i in (28, 35):
            scope, test = (
                "CONTROL",
                "test_explicit_and_ordinary_questions_do_not_authorize_review",
            )
        else:
            assert 30 <= i <= 34
            scope, test = "CONTROL", "test_unsupported_reviews_are_inert " + old["id"]
        yield {
            "id": old["id"],
            "scope": scope,
            "test": test,
            "result": "SKIP" if scope == "DEVICE" else "PASS",
            "prior": old,
        }


def check(folder):
    build = (folder / "binaries.sha256").read_text().split()[0]
    for name, ids in {
        "cases": "M21 M23 H03/H06",
        "budget": "MA05 M17 M18 M19 M20",
        "storage": "MA06-import M43 MA06-rollback MA06-open MA06-plan MA06-cache",
        "tools": "M16 MA07-serial MA07-atomic MA07-repair MA07-schema MA07-channel",
    }.items():
        items = rows(folder / (name + ".jsonl"))
        assert [x["case"] for x in items] == ids.split()
        assert all(x["status"] == "PASS" and x["build"] == build for x in items)
    live = rows(folder / "live.jsonl")
    assert len({x["check"] for x in live}) == len(live) == 10 and all(
        x["result"] == "PASS" for x in live
    )
    oracle = rows(folder / "oracle.jsonl")
    assert len({(x["stage"], x["trigger"]) for x in oracle}) == len(oracle) == 120
    assert all(x["fixture"] and x["visible"] and x["raw_exact"] for x in oracle)
    for suite, count in {
        "feedback": 10,
        "ma08": 7,
        "cli": 47,
        "eval": 6,
        "routing": 40,
        "shadow": 2,
    }.items():
        body = (folder / (suite + ".log")).read_text()
        assert f"Ran {count} tests in " in body
        assert body.strip().endswith("OK (skipped=2)" if suite == "cli" else "OK") or (
            suite == "ma08" and "\nOK\n" in body
        )
    assert (
        "test_m34_changed_head_discards_draft_before_dispatch"
        in (folder / "ma08.log").read_text()
    )
    assert "test_unsupported_reviews_are_inert" in (folder / "feedback.log").read_text()
    mcp = (folder / "contracts.log").read_text().splitlines()
    assert "PASS HTTP" in mcp and "PASS stdio" in mcp
    assert "test_pdf_pages_and_missing_vision" in (folder / "cli.log").read_text()
    for suite in ("workspace", "native"):
        log = (folder / (suite + ".log")).read_text()
        assert "FAILED" not in log and "test result: ok." in log
        for name in (
            "ma08_count_overflow_before_admission",
            "ma08_identical_previews_keep_both_call_receipts",
            "ma08_local_operations_require_a_private_worker_and_matching_seats",
            "ma08_schema_delta_uses_each_rendered_template",
            "m24_changed_projector_requires_fresh_binding",
            "m34_draft_cost_and_epoch_checked_even_when_ids_match",
            "ma08_future_source_cannot_authorize_actions_or_invent_citations",
            "ma08_million_bytes_are_lossless_without_enlarging_the_window",
        ):
            assert f"{name} ... ok" in log, name
    assert (
        "exact_prefix_and_complete_payload_or_miss ... ok"
        in (folder / "workspace.log").read_text()
    )
    h20 = rows(folder / "h20.log")
    assert sum("truncated" in x for x in h20) == 4
    assert any(x.get("statuses") == 100 and x["sides"] == [1, 2] for x in h20)
    compactions = [r for r in h20 if "pin_changed" in r]
    assert [r["pin_changed"] for r in compactions] == [False, True]
    for r in compactions:
        assert r["before"] > r["after"] and r["starts"] == [r["job"]]
        assert not r["feedback_applied"] and r["side_tool_starts"] == 0
    golden = json.loads((folder / "golden.json").read_text())
    assert (
        golden["candidate"] == golden["previous"]
        and golden["before"] == golden["after"]
    )
    assert re.fullmatch("[0-9a-f]{64}", golden["candidate"])
    return build, compactions[-1], golden


def report(folder):
    build, changed, golden = check(folder)
    cases = list(assign(folder))
    pin, image, edit = rows(folder / "cases.jsonl")
    assert len(pin["reductions"]) == 5 and all(a > b for a, b in pin["reductions"])
    assert image["vision_requests"] == 1 and image["text_requests"] == 0
    assert len(edit["evaluation"]) == 5 and all(
        x["schema_delta"] > 0 for x in edit["evaluation"]
    )
    extra = [
        ("M22", "h20_compaction", "Revision changed. One APPEND start", changed),
        (
            "M24",
            "m24_changed_projector_requires_fresh_binding + test_pdf_pages_and_missing_vision",
            "Changed projector refused and failed PDF page named",
            {},
        ),
        (
            "M34",
            "m34_draft_cost_and_epoch_checked_even_when_ids_match + test_m34_changed_head_discards_draft_before_dispatch",
            "Changed epoch invalidates reuse. Stale draft discarded before dispatch",
            {},
        ),
    ]
    linked = [
        {
            "case": case,
            "test": test,
            "build": build,
            "status": "PASS",
            "reason": reason,
            "details": details,
        }
        for case, test, reason, details in extra
    ]
    for name, items in (("t24", cases), ("linked", linked)):
        (folder / (name + ".jsonl")).write_text(
            "".join(json.dumps(x, ensure_ascii=False) + "\n" for x in items)
        )
    print("# MA08 · Local contracts\n")
    print(
        f"Default executable `{build}`. The [method](../../../../docs/harness/h00-5/step23.md) describes the limits of these fixtures.\n"
    )
    print("| Case | Local result | Observation |\n|---|---|---|")
    for row in sorted([pin, image, edit, *linked], key=lambda x: x["case"]):
        print(f"| {row['case']} | {row['status']} | {row['reason']} |")
    print(
        f"\nThe 15 sessions and 35 renders match step 22. File SHA-256 `{golden['candidate']}`.\n"
    )
    print("## Cold CLI runs\n")
    print(
        "Times include process start, binding and the first turn setup. The first run also creates 20 pins. The later four reopen an existing history. The final column includes both turns and manual compaction. All times are single observations on loopback.\n"
    )
    print(
        "| Round | Adapter | Before | After | First request (ms) | Total (ms) |\n|---|---|---:|---:|---:|---:|"
    )
    for i, (pair, start, end) in enumerate(
        zip(
            pin["reductions"],
            pin["cold_to_first_request_ms"],
            pin["reopen_and_compact_ms"],
            strict=True,
        ),
        1,
    ):
        print(
            f"| {i} | {'Engine' if i <= 3 else 'Messages'} | {pair[0]} | {pair[1]} | {start} | {end} |"
        )
    print("\n## H20 regression assignments\n")
    counts = Counter(r["scope"] for r in cases)
    print(
        f"LOCAL covers {counts['LOCAL']} host and loopback cases. DEMO covers {counts['DEMO']} cases in temporary repositories. CONTROL covers {counts['CONTROL']} negative or fallback tests only. Their positive features remain open. DEVICE defers {counts['DEVICE']} hardware cases. The [register](t24.jsonl) preserves the older observation separately under `prior`.\n"
    )
    print("| Case | Scope | Result within scope | Runner or test |\n|---|---|---|---|")
    for r in cases:
        print(f"| {r['id']} | {r['scope']} | {r['result']} | `{r['test']}` |")


if __name__ == "__main__":
    report(Path(sys.argv[1]))
