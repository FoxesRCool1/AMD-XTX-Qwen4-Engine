"""Rebuild the step 30 handoff. Exit 1 for release gaps and 2 for incomplete records."""

import argparse
import hashlib
import json
import sys
from collections import Counter
from pathlib import Path

from h00_27_collect import C
from h00_27_report import decisions
from h00_29_measure import BUILDS
from h00_bundle import PROGRAMS

ROOT = Path("bench/results/H00-20261216")
OUT = ROOT / "step30"
COMMANDS = "d0ca9a076ac54cff21772bbb5ae4a3b5028a4a71e2c21769d6792df5c381903f"


def require(condition, label):
    if not condition:
        raise ValueError(label)


def rows(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def keyed(records, key, expected):
    by_key = {r[key]: r for r in records}
    require(
        len(by_key) == len(records) and set(by_key) == set(expected),
        f"missing or duplicate {key}",
    )
    return by_key


def check_packages(cases, archives, commit):
    policies = {"blocking", "poll"}
    packages = keyed(archives, "policy", policies)
    for name, revision in [("control", C), ("candidate", commit)]:
        batch = keyed(
            [r for r in cases if r["case"] == "F25-" + name], "profile", policies
        )
        for policy, r in batch.items():
            require(r["build"] == revision and r["programs"].keys() == PROGRAMS, policy)
            if name == "control":
                require(set(r["matches"]) == PROGRAMS, "negative control")
                continue
            p = packages[policy]
            require(
                p["commit"] == commit and p["members"] == 13 and len(p["sha256"]) == 12,
                policy,
            )
            require(not r["matches"] and p["private_paths"] == 0, "F25")
            require(
                all(p["sha256"][n] == r["programs"][n] for n in PROGRAMS),
                "mixed archives",
            )


def checks(directory):
    build = json.loads((directory / "builds.json").read_text())
    commit = build["commit"]
    require(
        build["candidate"]["commit"] == commit
        and build["baseline"]["commit"].startswith("1b51f07"),
        "architecture revisions",
    )
    ci = rows(directory / "ci.jsonl")
    commands = "\n".join(r["command"] for r in ci)
    require(
        hashlib.sha256(commands.encode()).hexdigest() == COMMANDS, "CI command list"
    )
    require(
        all(
            r["case"] == f"ci-{i}"
            and r["exit"] == 0
            and r["build"] == commit
            and r["status"] == "PASS"
            for i, r in enumerate(ci)
        ),
        "CI",
    )
    require(
        ci[9]["selected"]
        == ["locate::tests::checkout_fallback_is_only_for_source_builds"],
        "portable lookup",
    )
    for test in (
        "m30_bad_checksum_rejected_before_staging",
        "m30_checks_across_chunks_and_rechecks_at_import",
    ):
        require(
            all(
                any(t.endswith("::" + test) for t in ci[i]["selected"]) for i in [7, 52]
            ),
            test,
        )
    host = keyed(
        rows(directory / "summary.jsonl"),
        "check",
        (
            "workspace",
            "native-blink",
            "build",
            "harness-all",
            "build-blink",
            "cli-blink",
            "build-again",
        ),
    )
    require(
        all(r["commit"] == commit and r["exit"] == 0 for r in host.values()),
        "reference host suite",
    )
    for name in ("workspace", "native-blink"):
        require(host[name]["rust"]["ok"] > 0 and not host[name]["rust"]["FAILED"], name)
    require(
        host["harness-all"]["python"] == {"ran": ci[53]["ran"], "skipped": 2}
        and host["cli-blink"]["python"] == {"ran": 2, "skipped": 0},
        "Blink rerun",
    )
    cases = rows(directory / "cases.jsonl")
    require(
        len(cases) == 6 and all(r["status"] == "PASS" for r in cases),
        "package or rollback case",
    )
    check_packages(cases, rows(directory / "bundles.jsonl"), commit)
    old = {"rollback-rc2": build["fallback"], "rollback-comparison": BUILDS["B"]}
    back = keyed([r for r in cases if r["case"].startswith("rollback-")], "case", old)
    for name, r in back.items():
        require(
            r["old_build"] == old[name]
            and r["build"] == build["cli"]
            and r["versions"] == [6, 7, 6, 7]
            and (r["pins"], r["events"], r["attachments"], r["tests"]) == (7, 35, 1, 1),
            name,
        )
    adapters = rows(directory / "adapters.jsonl")
    keyed(
        adapters,
        "case",
        [
            "M48",
            "M44",
            "MA11-missing",
            "MA11-diagnostics",
            "MA11-text",
            "MA11-shadow",
            "MA11-rollback",
        ],
    )
    require(
        all(r["build"] == build["cli"] and r["status"] == "PASS" for r in adapters),
        "adapter suite",
    )
    golden = build["golden"]
    original = json.loads((ROOT / "golden-a.json").read_text())["sessions"]
    require(
        golden["rendered"] == {k: v["rendered"] for k, v in original.items()}
        and golden["changes"] == {"F03": 15, "F08": 3}
        and commit[:12] in golden["version"],
        "golden",
    )
    return host


def review(directory):
    host = checks(directory)
    table = []

    def add(goal, actual, sample, evidence, status="PASS"):
        table.append(
            {
                "goal": goal,
                "actual": actual,
                "sample": sample,
                "evidence": evidence,
                "status": status,
            }
        )

    add(
        "Lokale CI und Zusatzprüfungen", "Alle Befehle mit Exit 0", "52 + 3", "ci.jsonl"
    )
    for name in ("workspace", "native-blink"):
        r = host[name]["rust"]
        add(
            name + " mit lokalen Referenzen",
            f"{r['ok']} bestanden",
            f"{r['skipped']} übersprungen, {r['ignored']} ignoriert",
            "summary.jsonl",
        )
    py = host["harness-all"]["python"]
    add(
        "Python-Harness",
        f"{py['ran'] - 2} Standard, 2 mit Blink",
        py["ran"],
        "summary.jsonl",
    )
    add(
        "Q-T10, F25",
        "0 private Pfade, vorher 6 Treffer je Paket",
        "2 × 6 Programme",
        "cases.jsonl",
    )
    add(
        "M30 im neuen Build",
        "Prüfsumme vor Reservierung und beim Import",
        "2 Tests",
        "ci.jsonl",
    )
    add(
        "Zurück zu B",
        "6 → 7 → 6 → 7, getrennt fortgesetzt",
        "2 Clients, je 35 Ereignisse",
        "cases.jsonl",
    )
    add("MA11", "Lokaler HTTP-Testserver und Offline-Ablehnung", 7, "adapters.jsonl")
    add(
        "Parität mit A",
        "Prompts und Token-IDs gleich",
        "15 Sitzungen, 35 Anfragen",
        "builds.json",
    )
    add("Öffentliche CI", "Kein Push", 0, "ci.jsonl", "SKIP")

    growth = [
        row
        for run in ("growth", "repeat")
        for row in rows(ROOT / f"step16-followup/{run}.jsonl")
    ]
    require(len(growth) == 4, "F31")
    ratios = [r["F31 late over early"] for r in growth]
    add(
        "B · F31 ≤ 1,5×",
        f"{sum(x <= 1.5 for x in ratios)}/4 im Ziel",
        "4 × 1000 Turns",
        "../step16-followup/results.md",
        "FAIL" if max(ratios) > 1.5 else "PASS",
    )
    matrix = decisions()
    require(matrix == rows(ROOT / "step27/matrix.jsonl"), "step 27 changed")
    counts = Counter(r["status"] for r in matrix)
    add(
        "C · Pflichtfälle",
        f"{counts['PASS']} bestanden, {counts['FAIL']} Fehler, {counts['OFFEN']} offen",
        len(matrix),
        "../step27/results.md",
        "FAIL" if counts["FAIL"] else "OFFEN" if counts["OFFEN"] else "PASS",
    )
    (demo,) = rows(ROOT / "step28/real.jsonl")
    require(
        not demo["fixture"]
        and demo["cli"] == BUILDS["C"]
        and demo["status"] == "PASS"
        and demo["applied"] == demo["checks"] == 1
        and not demo["open_effects"]
        and demo["final_journal_entries"] == 44,
        "step 28",
    )
    add(
        "C · XTX → CPU → XTX",
        "1 Test, 1 Apply, keine offene Wirkung",
        "1 Sitzung",
        "../step28/real.jsonl",
    )
    proof = "../step29/results.md"
    archived = json.loads((OUT / "step29-hashes.json").read_text())
    require("summary.json" in archived and len(archived) == 32, "step 29 manifest")
    for name, digest in archived.items():
        data = (ROOT / "step29" / name).read_bytes()
        require(hashlib.sha256(data).hexdigest() == digest, name)
    summary = json.loads((ROOT / "step29/summary.json").read_text())
    h19 = summary["h19"]
    require(len(h19) == 9 and len(summary["hot"]) == 36, "step 29 coverage")
    for arm in "BC":
        time = sum("non_model" in r["failures"].get(arm, []) for r in h19)
        writes = sum("bytes" in r["failures"].get(arm, []) for r in h19)
        add(
            arm + " · H19",
            f"{time} Zeit- und {writes} Schreibziele verfehlt",
            "9 × 5 Turns",
            proof,
            "FAIL" if time or writes else "PASS",
        )
    hot = [r for r in summary["hot"] if r["metric"] != "wall_ms"]
    add(
        "95-%-Obergrenze unter 1 %",
        f"{sum(r['status'] == 'PASS' for r in hot)}/{len(hot)} Vergleiche, GPU-Kopien ungeprüft",
        "30 Paare je Zelle",
        proof,
        "OFFEN",
    )
    add(
        "C · H20-Pins",
        f"{360 - len(summary['pin_misses'])} exakt",
        360,
        proof,
        "FAIL" if summary["pin_misses"] else "PASS",
    )
    m = summary["matrix"]
    add(
        "H20 vollständig",
        f"{m['received']} erfasst, {m['missing_count']} fehlen",
        m["expected"],
        proof,
        "FAIL" if m["issues"] else "OFFEN" if not m["passed"] else "PASS",
    )
    repeat = summary["decode_repeat"]
    cell = repeat["cells"]["candidate/131072/decode/btw"]
    add(
        "128K · Decode-Gegenlauf",
        f"{cell['visible']} sichtbare Nebenantworten, {cell['errors']} Fehler",
        cell["attempts"],
        proof,
        "PASS" if repeat["passed"] else "FAIL",
    )
    pairs = summary["cost"]["pairs"]
    add(
        "200 Side-Tokens unter 700 ms Zusatzzeit",
        f"{pairs[0]['added_ms']:.0f} ms im ersten Paar",
        f"{len(pairs)}/15 Paare",
        proof,
        "FAIL" if summary["cost"]["issues"] or len(pairs) < 15 else "PASS",
    )
    for r in summary["quality"]:
        if r["group"] in ("internal", "HumanEval"):
            a, b = r["solved"]
            add(
                r["group"] + " · Textvergleich",
                f"C {a}, D {b} gelöst, Gleichwertigkeit offen",
                r["n"],
                proof,
                "OFFEN",
            )
    return table, summary["issues"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        type=Path,
        help="check a new reduction without replacing archived results",
    )
    directory = parser.parse_args().check
    table, issues = review(directory or OUT)
    failed = int(bool(issues) or any(r["status"] in ("OFFEN", "FAIL") for r in table))
    print(Counter(r["status"] for r in table))
    if directory:
        return failed
    (OUT / "matrix.jsonl").write_text(
        "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in table)
    )
    lines = [
        "# Schritt 30 · Abnahme",
        "",
        "[Entscheidungen und Wiederholung](../../../../docs/harness/h00-5/step30.md)",
        "",
        "Die neuen lokalen Prüfungen und die historischen Messungen auf B und C gelten jeweils nur für den bezeichneten Stand.",
        "",
        "| Ziel | Ist | Stichprobe | Beleg | Ergebnis |",
        "|---|---|---|---|---|",
    ]
    lines += [
        "| {goal} | {actual} | {sample} | [Daten]({evidence}) | {status} |".format(**r)
        for r in table
    ]
    (OUT / "results.md").write_text("\n".join(lines) + "\n")
    return failed


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (
        ValueError,
        KeyError,
        TypeError,
        OSError,
        AssertionError,
        IndexError,
    ) as error:
        print("Evidence incomplete", error, file=sys.stderr)
        sys.exit(2)
