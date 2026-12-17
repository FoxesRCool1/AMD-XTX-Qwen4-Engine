"""Mandatory evidence and negative controls for the C regression register."""

CONTROLS = {
    19: "Blink-Intent nur im Schattenbetrieb",
    28: "Kein bestätigter Rückkanal für normale Fragen",
    30: "Kein typisierter Korrekturpfad",
    31: "Keine Zustellung nach Planänderung",
    32: "Keine Zusammenführung von Reviews",
    33: "Kein Review-Timeout pro Aktion",
    34: "Keine späte Review-Zustellung nach STOP",
    35: "Keine Übernahme über eine validierte Referenz",
}
DEVICES = {
    1: "native",
    2: "native",
    4: "fence",
    12: "native",
    13: "bounds",
    14: "full",
    16: "fence",
    17: "fence",
    24: "pending",
    25: "bounds",
    26: "fence",
    27: "pending",
    36: "questions",
}


def verify_coverage(load, result, unit, demos, matches):
    required = {
        "control",
        "work",
        "queue",
        "live_safety",
        "status",
        "run",
        "store",
        "budgets",
        "storage",
        "parser",
        "actions",
        "ma08",
        "ma09",
        "switch",
        "diagnostics",
        "migrate",
        "crash",
    }
    groups = {r["group"] for r in load("groups") if r["exit"] == 0}
    assert groups >= required, required - groups
    assert unit("seeded_transitions") and unit("reservations_and_restarts")
    assert len(demos) == 22 and matches("shadow", "Ran 2 tests", "OK")
    state = load("state")
    assert len(state) == 4 and {
        r["profile"] for r in state if r["transitions"] >= 10000
    } == {"R1", "R2", "R3", "F"}
    expected = {
        f"{prefix}{i:02}"
        for prefix, total in (("T", 24), ("Q-T", 10), ("M", 50), ("E", 56))
        for i in range(1, total + 1)
    }
    assert set(result) == expected, expected.symmetric_difference(result)
    assert all(
        r["evidence"] and (r["status"] == "PASS" or r["reason"])
        for r in result.values()
    )
