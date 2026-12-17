"""Build the 140 decisions from reduced evidence. Any missing proof fails the gate."""

import json
import sys
from collections import Counter

from h00_23_report import DEVICE, GIT, LOCAL
from h00_27_collect import OUT, C, save
from h00_27_gate import CONTROLS as controls
from h00_27_gate import DEVICES as devices
from h00_27_gate import verify_coverage


def load(file):
    return [json.loads(s) for s in (OUT / f"{file}.jsonl").read_text().splitlines()]


def decisions():
    cmd = {r["check"]: r for r in load("commands")}
    rust = {r["test"].split("::")[-1] for r in load("rust") if r["result"] == "ok"}
    logs = {r["group"]: "\n".join(r["evidence"]) for r in load("checks")}
    models = {r["case"] for r in load("models") if r["status"] == "PASS"}
    gpu = {r["group"] for r in load("gpu") if r["passed"] and r["rows"]}
    active = [r for r in load("process") if not r["replaced"]]
    result = {}

    def put(key, check, proof, reason="", missing="OFFEN"):
        assert key not in result
        result[key] = {
            "id": key,
            "build": C,
            "status": "PASS" if check else missing,
            "evidence": proof,
            "reason": "" if check else reason or "Beleg unvollständig",
        }

    def unit(prefix):
        return any(test.startswith(prefix) for test in rust)

    def suite(*names):
        return all(cmd.get(name, {}).get("exit") == 0 for name in names)

    def matches(group, *terms):
        return all(term in logs.get(group, "") for term in terms)

    def ok(key):
        return result[key]["status"] == "PASS"

    demos = {r["case"] for r in load("h20-git-demo")}
    assert devices.keys() == DEVICE.keys()
    side = (load("fence") if "fence" in gpu else []) + (
        load("tty") if "tty" in gpu else []
    )
    cases = {r.get("case") for r in side}
    released = any(
        r.get("case") == "disconnect_prefill"
        and r["closed_before_usage"]
        and r["released_pages"] > 0
        for r in side
    )
    resumed = any(
        r.get("case") == "resume" and r["interrupted"] and r["equal"] for r in side
    )
    bounds = load("bounds") if "bounds" in gpu else []
    partial = {
        26: "Abbruch vor Nutzungsdaten geprüft. Typisierte Feedback-Frames fehlen.",
        27: "Speicher und Folgedialog geprüft. Wartende Reviews fehlen.",
        36: "100 Fragen bei 128K ohne Feedback. Vergleich mit Feedback fehlt.",
    }
    native = load("native")
    reference = [
        json.loads(s)
        for s in (OUT.parent / "phase3/native.jsonl").read_text().splitlines()
    ]

    def scores(data):
        return [{k: v for k, v in x.items() if k != "keep_free"} for x in data]

    parity = len(native) == 24 and scores(native) == scores(reference)
    for i in range(1, 57):
        key = f"E{i:02}"
        if i in GIT:
            put(
                key,
                suite("h20-git-demo") and set(GIT[i].split()) <= demos,
                "h20-git-demo · " + GIT[i],
            )
        elif i in LOCAL:
            need = {
                3: "h20-order",
                5: "harness-all",
                6: "cli-h20",
                7: "cli-h20",
                8: "live-safety",
                9: "workspace",
                10: "workspace",
                11: "h20-git-demo",
                15: "h20-order",
                18: "cli-h20",
                20: "cli-h20",
                21: "live-safety",
                22: "h20-compaction",
                23: "harness-all",
                29: "h20-compaction",
                45: "h20-order",
                46: "workspace",
                51: "workspace",
            }[i]
            good = (
                matches("harness-fixed", "OK (skipped=2)")
                if need == "harness-all"
                else suite(need)
            )
            if need == "workspace":
                good &= unit(LOCAL[i].split()[0])
            if i in (6, 8):
                good &= matches("ma08", "OK", LOCAL[i].split("Admission.")[-1])
            if i in (7, 8, 10, 11, 21):
                good &= suite("live-safety")
            put(key, good, LOCAL[i])
        elif i in devices:
            case = devices[i]
            passed = case in gpu
            if case == "native":
                passed &= parity
            if i == 4:
                passed = suite("h20-compaction") and {"compaction", "snapshot"} <= cases
            if i in (16, 17):
                passed = ("resize" if i == 16 else "hangup") in cases
            if i == 13:
                passed &= any(
                    r["case"] == "foreign_owner" and r["refused"] for r in bounds
                )
            if i == 14 and passed:
                data = load("full")
                passed = len(data) == 6 and all(
                    r["ok"] and r["main_equal"] for r in data
                )
            if i == 25:
                passed &= sum(r["case"] == "growth" and r["ok"] for r in bounds) == 12
            if i == 26:
                passed = released and resumed
            if i == 36 and passed:
                answers = load("questions")
                passed = (
                    sum(r.get("warmup") is False and r["ok"] for r in answers) == 100
                    and answers[-1]["equal"]
                )
            if i in partial and passed:
                put(key, False, DEVICE[i], partial[i])
            else:
                put(
                    key,
                    passed,
                    DEVICE[i],
                    "XTX-Nachweis fehlt oder unvollständig",
                    "FAIL" if i in (16, 17) else "SKIP",
                )
        else:
            put(key, False, "h20-scorer · shadow", controls[i])

    power = {
        r["case"]
        for r in load("power")
        if r["status"] == "PASS" and r["states"]["old"] and r["states"]["new"]
    }
    for i in range(1, 24):
        key = f"T{i:02}"
        samples = [r for r in active if key in r["check"].split()]
        groups = {r["group"] for r in samples}
        complete = bool(samples)
        reason = ""
        if i in (2, 3, 4, 8):
            complete &= "card" in groups and "effects" in gpu
        if i in (11, 12, 18):
            complete &= "store" in groups
        if i == 12:
            complete &= len(power) == 5 and "faults" in groups
        if i == 17:
            complete &= "run-card" in groups and "run" in gpu
        if i == 22:
            complete = False
            reason = "100 Abbrüche und 10 Minuten Idle geprüft. Mehrstündiger Lastwechsel auf Wunsch vertagt."
        failed = any(r["result"] != "PASS" for r in samples)
        put(
            key,
            complete and not failed,
            "process · " + ", ".join(sorted(groups)) + f" ({len(samples)})",
            reason,
            "FAIL" if failed else "OFFEN",
        )
    put(
        "T24", all(ok(f"E{i:02}") for i in range(1, 57)), "E01–E56", "H20 unvollständig"
    )
    packages = {
        r["policy"] for r in load("bundles") if r["commit"] == C and r["members"] == 13
    }
    clean = len(cmd) == 60 and all(r["exit"] == 0 for r in cmd.values())
    tests = [
        (
            suite("workspace", "native-blink", "all-features", "build", "build-blink"),
            "commands · features + rust",
        ),
        (
            ok("T23")
            and suite("cli-controls")
            and matches("golden", "ok   read ", "ok   cut-call"),
            "T23 · golden · cli-controls",
        ),
        (
            ok("T01") and ok("T03") and suite("storage-missing"),
            "T01 · T03 · storage-missing",
        ),
        (
            ok("T19") and unit("all_queued_commands_observe_the_same_limit"),
            "T19 · all_queued_commands_observe_the_same_limit",
        ),
        (ok("T12") and suite("storage-upgrade"), "T12 · storage-upgrade"),
        (
            unit("admission_vectors")
            and matches("mutation", "Number(32768)", "Number(262144)", "FAILED"),
            "admission_vectors · mutation",
        ),
        (
            unit("shutdown_joins_encoder")
            and unit("invalid_changes_leave_the_journal")
            and unit("failed_second_stage_releases_first"),
            "shutdown_joins_encoder · invalid_changes · failed_second_stage",
        ),
        (
            parity and "native" in gpu,
            "native · 24 Vergleiche mit phase3/native, variable VRAM-Reserve ausgenommen",
        ),
        (suite("architecture", "lint-lines"), "architecture · lint-lines"),
        (
            packages == {"poll", "blocking"} and clean,
            "commands · bundles · harness-fixed",
        ),
    ]
    for i, (passed, proof) in enumerate(tests, 1):
        put(
            f"Q-T{i:02}",
            passed,
            proof,
            "Zwei veraltete Harness-Prüfungen auf C, korrigierter Lauf separat"
            if i == 10
            else "Teilnachweis fehlt",
            "FAIL" if i == 10 else "OFFEN",
        )
    for i in range(1, 51):
        key = f"M{i:02}"
        prefix = key.lower() + "_"
        if i <= 15 or i == 24:
            put(key, unit(prefix), "rust · " + prefix)
        elif i in (16, 17, 18, 19, 20, 21, 23, 35, 36, 37, 38, 39, 41, 43, 44, 48):
            put(key, key in models, "models · " + key)
        elif i == 22:
            put(
                key,
                suite("h20-compaction")
                and {r["pin_changed"] for r in load("h20-compaction")} == {True, False},
                "h20-compaction · APPEND + live_pin",
            )
        elif i in (25, 26, 27):
            passed = {
                25: unit("m25_") and matches("ma09", "test_m25_"),
                26: matches("routing", "m26_same_width", "m26_encoder_replacement"),
                27: matches("ma09", "test_m27_", "OK"),
            }[i]
            put(key, passed, "rust · routing · ma09")
        elif i in (28, 29, 30):
            put(
                key,
                any(
                    prefix in line and line.endswith("... ok")
                    for line in logs["snapshot-c"].splitlines()
                ),
                "snapshot-c · snapshot-fixed",
                "Prüfsumme auf C erst nach Reservierung geprüft. Lokale Korrektur besteht.",
                "FAIL",
            )
        elif i == 31:
            put(
                key,
                ok("E02") and released and resumed,
                "E02 · disconnect_prefill · resume",
            )
        elif i == 32:
            put(
                key,
                matches("ma08", "test_serial ", "serial Side elapsed_ms", "OK")
                and ok("E15"),
                "ma08 · h20-order",
            )
        elif i == 33:
            put(
                key,
                False,
                "models · M33",
                "Transport meldet 2 → 1 Slots, HTTP lief bereits seriell. Echter Wechsel von parallel auf seriell fehlt.",
            )
        elif i == 34:
            put(
                key,
                unit("m34_") and matches("ma08", "test_m34_", "OK"),
                "rust · ma08 · m34",
            )
        elif i == 40:
            put(
                key,
                "rollback" in gpu and unit("m40_"),
                "rollback · XTX 35B, simulierter Ladefehler",
            )
        elif i == 42:
            put(
                key,
                ok("T12")
                and any(
                    "ENOSPC" in r["check"] for r in active if r["group"] == "faults"
                ),
                "faults · ENOSPC · power-v6",
            )
        elif i in (45, 46):
            put(
                key,
                suite("h20-scorer", "h20-order", "h20-compaction") and ok("E06"),
                "h20-scorer · h20-compaction · E06",
            )
        elif i == 47:
            put(key, unit("ma08_future_source"), "rust · ma08_future_source")
        elif i == 49:
            put(
                key,
                False,
                "models · M49-refusal · E50",
                "Chat verweigert Push. Positive Freigabe über einen Modellwechsel fehlt.",
            )
        elif i == 50:
            put(
                key,
                False,
                "models · M50-loopback · T19",
                "100 Sitzungszweige und abgewiesene Wechsel. Native Forks mit aktiver Queue fehlen.",
            )
    verify_coverage(load, result, unit, demos, matches)
    return sorted(result.values(), key=lambda r: ("TQME".index(r["id"][0]), r["id"]))


def main():
    matrix = decisions()
    save("matrix.jsonl", matrix)
    counts = Counter(r["status"] for r in matrix)
    lines = [
        "# Schritt 27 · Stand C",
        "",
        " · ".join(f"{n} {s}" for s, n in sorted(counts.items())),
        "",
        "Ein PASS gilt für den angegebenen Prüfpfad. Die Git-Demo benutzt lokale Bare-Repositories. Ergänzende Korrekturen sind separat dokumentiert.",
        "",
        "| ID | Stand | Beleg | Fehlende Bedingung oder Befund |",
        "|---|---|---|---|",
    ]
    for row in matrix:
        lines.append("| {id} | {status} | {evidence} | {reason} |".format(**row))
    (OUT / "results.md").write_text("\n".join(lines) + "\n")
    print(counts)
    sys.exit(0 if counts["PASS"] == 140 else 1)


if __name__ == "__main__":
    main()
