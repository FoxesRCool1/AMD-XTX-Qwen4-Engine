"""Generate the step 26 evidence table from the measured release artifacts."""

import json
import re
import sys
from pathlib import Path

from h00_19_verify import sha
from h00_21_report import golden


def check(out, previous, baseline):
    build = sha(out / "verified")

    def cases(name):
        data = [json.loads(row) for row in (out / name).read_text().splitlines()]
        assert data and all(r["build"] == build and r["status"] == "PASS" for r in data)
        return {r["case"]: r for r in data}

    tests = cases("cases.jsonl")
    assert len(tests) == 7
    assert tests["M44"]["external_calls"] == tests["M48"]["network_calls"] == 0
    assert tests["MA11-missing"]["old_contract"]
    assert tests["MA11-diagnostics"]["secret_leaks"] == 0
    assert tests["MA11-text"]["role_collapse"] == "refused"
    assert tests["MA11-rollback"]["versions"] == [6, 7, 6]
    assert (
        tests["MA11-shadow"]["edits_each"] == tests["MA11-shadow"]["checks_each"] == 1
    )
    cpu = cases("text.jsonl")["MA10-text"]
    native = json.loads((out / "xtx.jsonl").read_text())
    assert native["status"] == "PASS" and native["build"] == sha(out / "native")
    assert native["reason"] == "MAPLE" and native["result"] == cpu["answer"]
    assert len(cases("switch.jsonl")) == 8
    for name in ["unit", "native"]:
        log = (out / f"{name}.log").read_text()
        assert "test result: ok." in log and "FAILED" not in log
        assert "ma11_checkpoint5_third_adapter ... ok" in log
        assert (
            "ma11_shadow_withholds_changed_roles_and_legacy_bypasses_projection ... ok"
            in log
        )
    for name in ["cli", "blink", "architecture"]:
        assert re.search(r"^OK( |$)", (out / f"{name}.log").read_text(), re.MULTILINE)
    assert sha(out / "verified") == sha(out.parent / "release/crimson")
    assert sha(out / "native") in (out / "binaries.sha256").read_text()
    changed = re.findall(
        r"^\+\w+  (.+)$", (out / "fixture.diff").read_text(), re.MULTILINE
    )
    assert changed == [
        f"crates/agent/src/backend/{f}.rs" for f in ["adapter", "fixtures", "registry"]
    ]
    current = out / "verified.json"
    assert golden(previous, current) == json.loads((out / "golden.json").read_text())
    b, c = [json.loads(p.read_text())["sessions"] for p in (baseline, current)]
    assert b.keys() == c.keys() and len(c) == 15
    for key in b:
        for field in ("tools", "rendered"):
            assert b[key][field] == c[key][field], (field, key)
        for row in c[key]["rendered"]:
            assert len(row["ids_sha256"]) == len(row["prompt_sha256"]) == 64
    print("""# Step 26 · Stand C

[Method and scope](../../../../docs/harness/h00-5/step26.md) · [Release binaries](binaries.sha256)

| Case | Result | Observation |
|---|---|---|""")
    for key, row in tests.items():
        fields = [
            f"{k} = {v}"
            for k, v in row.items()
            if k
            not in {
                "build",
                "old_build",
                "reason",
                "profile",
                "status",
                "case",
                "result",
                "test",
                "child_peak_kib",
                "wall_ms",
            }
        ]
        print(f"| [{key}](cases.jsonl) | PASS | {', '.join(fields)} |")
    print("""| [Native model](xtx.jsonl) | PASS | XTX 35B Q8 65,536 returned MAPLE |
| [Real text fallback](text.jsonl) | PASS | CPU 27B returned the pinned name |
| [Checkpoint 5](fixture.diff) | PASS | Three files changed, UTF-16 adapter passed in both Rust builds |
| [Switch regression](switch.jsonl) | PASS | Eight loopback cases |
| [Golden](golden.json) | PASS | 15 sessions match step 25, all 35 prompt and token hashes and tool order match B |""")
    print(f"\nB recording SHA-256 `{sha(baseline)}`")


if __name__ == "__main__":
    check(*(Path(arg) for arg in sys.argv[1:]))
