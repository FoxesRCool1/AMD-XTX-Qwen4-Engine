"""Validate and compare private native restart measurements."""

import hashlib
import json
import sqlite3
from contextlib import closing


def events(state, after=0):
    with closing(sqlite3.connect(next(state.rglob("history.sqlite")))) as db:
        return [
            (i, k, json.loads(v))
            for i, k, v in db.execute(
                "select seq,kind,data from events where seq>? order by seq", (after,)
            )
        ]


def summary(state, out, before, capacity):
    ev = events(state, before)
    rows = [json.loads(line)["data"] for line in (out / "out").read_text().splitlines()]
    engine = rows[1]
    assert all(
        json.loads(line)["branch"] == "main"
        for line in (out / "out").read_text().splitlines()
    )
    assert "released all tracked buffers" in (out / "log").read_text()
    assert rows[-1]["estimated"] is False
    assert not any(k in {"compact", "tool_reuse", "tool_cancelled"} for _, k, _ in ev)
    assert (
        engine["settings"]["temperature"] == 0
        and engine["slots"] == 1
        and engine["capacity"] == capacity
        and engine["draft_depth"] == 2
    )
    calls = []
    for i, k, d in ev:
        if k == "reply":
            t = d["timings"]
            calls.append(
                {
                    "n": d["usage"]["prompt_tokens"],
                    "load": t["load_ms"],
                    "cache": t["cache_n"],
                    "fresh": t["prompt_n"],
                    "prefix": t["prefix_n"],
                    "ms": t["prompt_ms"],
                    "visible": d["visible_ms"],
                    "tool_ms": d.get("tool_ms"),
                    "checkpoint": t.get("native_checkpoint"),
                }
            )
            assert calls[-1]["n"] == t["cache_n"] + t["prompt_n"]
    row = {
        "calls": calls,
        "turn_ms": [d["elapsed_ms"] for _, k, d in ev if k == "turn"],
        "prompts": [d["prompt"] for _, k, d in ev if k == "request"],
        "tools": [(d["name"], d["input_hash"]) for _, k, d in ev if k == "tool_start"],
        "results": [d["output"] for _, k, d in ev if k == "tool_end"],
        "answers": [d["answer"] for d in rows if "answer" in d],
        "run": json.loads((out / "run").read_text()),
        "peak_vram": max(
            int(x.split()[1]) for x in (out / "gpu").read_text().splitlines()
        ),
    }
    (out / "summary").write_text(json.dumps(row))
    print(out.name, calls[-1], len(row["tools"]), row["answers"][-1], flush=True)
    return row


def compare(root, names):
    # Compare raw ID sequences privately. Report the first different position,
    # including a length difference, without printing reversible token IDs.
    from itertools import zip_longest

    ref = root / names[0]
    baseline = json.loads((ref / "summary").read_text())
    assert len(names) >= 2
    for name in names[1:]:
        out = root / name
        row = json.loads((out / "summary").read_text())
        assert row["run"]["pid"] != baseline["run"]["pid"]
        for field in ("prompts", "tools", "results", "answers"):
            assert row[field] == baseline[field], (name, field)

        def tokens(folder):
            return [
                json.loads(line)["ids"]
                for line in (folder / "tokens").read_text().splitlines()
            ]

        assert len(tokens(ref)) == len(baseline["calls"]) == 2
        for call, (a, b) in enumerate(zip(tokens(ref), tokens(out), strict=True)):
            pos = next(
                (i for i, (x, y) in enumerate(zip_longest(a, b)) if x != y), None
            )
            assert pos is None, (name, call, pos)
        print(
            name, "identical", hashlib.sha256((out / "tokens").read_bytes()).hexdigest()
        )
