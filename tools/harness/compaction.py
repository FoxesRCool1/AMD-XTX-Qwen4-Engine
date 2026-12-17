"""H07 mechanical check. Run under the local XTX wrapper with a vision server."""

import argparse
import hashlib
import json
import os
import sqlite3
import subprocess
from contextlib import closing
from pathlib import Path

CODE = "MAPLE-472"
PIN = "Keep the workspace read-only."
CORRECTION = "Correction: use the green variant instead of blue."
QUESTION = "What project codename did you choose earlier? Reply only with the codename. If missing, reply UNKNOWN."


def seed(project, command, warm):
    # Only the early assistant response contains the answer. Keep it away
    # from both ends of a long paragraph and out of the system prompt.
    filler = "A supporting note was recorded for review. " * 48
    answer = f"{filler}\nDecision: The project codename is {CODE}.\n{filler}"
    call = {"id": "probe", "function": {"name": "read_range", "arguments": '{"path":"absent.py"}'}}
    replay = project.parent / "replies.json"
    messages = [{"content": answer}, {"tool_calls": [call]}, {"content": "The read failed."}]
    replies = [
        {"choices": [{"message": m, "finish_reason": "tool_calls" if "tool_calls" in m else "stop"}],
         "usage": {"completion_tokens": 10}} for m in messages
    ]
    replay.write_text(json.dumps(replies[:1]))
    prefix = "Archived inventory. " + "item " * 2500 if warm else ""
    command("run", "--replay", replay, prefix + "Choose a project codename. Start with the blue variant.")
    replay.write_text(json.dumps(replies[1:]))
    command("run", "--replay", replay, "Inspect absent.py.")


def run(binary, dest, warm, automatic, baseline=False):
    root = dest.resolve()
    project = root / "project"
    project.mkdir(parents=True)
    env = dict(os.environ, AMD_AGENT_HOME=str(root / "state"))

    def command(cmd, *args):
        invocation = [binary, "agent", cmd, "--workspace", project, "--json",
                      "--port", "18971", "--effort", "off", "--per-call", "96", *args]
        return json.loads(subprocess.check_output(invocation, env=env, stderr=subprocess.PIPE, timeout=100))

    def data(*args):
        return command(*args)["data"]

    seed(project, command, warm)
    data("attach", Path("refs/vision/img/small100.png").resolve())
    data("pin", PIN)
    original = data("recall")
    assert CODE in original["messages"][1]["content"]
    assert any(m["role"] == "tool" and "unknown path" in m["content"] for m in original["messages"])
    data("fork", "work")
    db_path = next(root.rglob("history.sqlite"))
    samples = []
    controls = []

    def live(question, *flags):
        answer = data("run", *flags, question)["answer"].strip()
        with closing(sqlite3.connect(db_path)) as db:
            row = db.execute("select data from events where kind='reply' order by seq desc limit 1").fetchone()
        reply = json.loads(row[0])
        usage = reply["usage"]
        details = usage["prompt_tokens_details"]
        timing = reply["timings"]
        assert details["image_tokens"] > 0
        assert usage["prompt_tokens"] == timing["prompt_n"] + timing["cache_n"]
        return answer, {k: timing[k] for k in (
            "prefix_n", "cache_n", "evicted_n", "thinned_n", "prompt_n", "prompt_ms", "image_n"
        )}

    for i in range(5):
        prompt = CORRECTION if i == 0 else f"Round {i + 1}."
        control, _ = live(prompt + " Reply only 712. No tools.")
        answer, before = live("Repeat only 712. No tools.")
        controls.extend([control, answer])
        old = data("recall")
        expected = list(old["messages"])
        if automatic:
            # Keep the actual server window. Leave room for the previous
            # input plus 20 tokens, too little for the next turn unedited.
            previous = data("context")
            usable = previous["input"] + 20
            cap = str(previous["window"] - 1536 - usable)
            # The failed read is already complete even when its output
            # leaves the active history. Do not ask for a retry.
            prompt = "File inspection is complete. Do not call tools. Reply only 712."
            expected.append({"role": "user", "content": prompt})
            try:
                answer, after = live(prompt, "--tokens", cap, "--per-call", cap, "--seconds", "20")
            except subprocess.CalledProcessError as e:
                # The older client may call tools again after erasing
                # the failed read. Record the incomplete comparison and
                # continue to the other length. Never waive a candidate failure.
                if not baseline or b"protected context too large" not in e.stderr:
                    raise
                report = {"client": hashlib.sha256(Path(binary).read_bytes()).hexdigest(),
                          "automatic": True, "failed_cycle": i + 1, "error": e.stderr.decode().strip(),
                          "controls": controls, "cycles": samples, "context": data("context")}
                (root / "result.json").write_text(json.dumps(report, indent=2))
                print(dest, "INCOMPLETE at cycle", i + 1, report["error"], flush=True)
                return report
            controls.append(answer)
            rewrite = data("context")["last"]
            assert rewrite["before"] > usable >= rewrite["after"]
        else:
            rewrite = data("compact")["last"]
        assert data("recall", "compact")["messages"] == expected
        active = data("recall")
        assert [m for m in expected if m["role"] == "user"] == [
            m for m in active["messages"] if m["role"] == "user"
        ]
        assert active["pins"] == [PIN] and active["attachments"] == original["attachments"]
        if not automatic:
            answer, after = live(QUESTION if i == 4 else "Reply only 712. No tools.")
            if i != 4:
                controls.append(answer)
        context = data("context")
        if "cache_before" in rewrite:
            assert rewrite["cache_before"]["cached"] == before["cache_n"]
            assert context["last"]["cache_after"]["cached"] == after["cache_n"]
            assert context["last"]["cache_after"]["evictions"] == after["evicted_n"]
            assert not rewrite["prefix_estimated"]
            assert rewrite["common_prefix"] == after["prefix_n"]
        samples.append({"before": before, "after": after, "rewrite": rewrite,
                        "visible": CODE in json.dumps(active["messages"])})
    assert len({r["rewrite"]["source"] for r in samples}) == 5
    color = None
    if automatic:
        color, _ = live("Which variant applies after my correction? Reply only with the color.")
        answer, _ = live(QUESTION)
        context = data("context")
    if "cache_before" in rewrite:
        origin = context["recall"]
        archive = data("recall", "compact", str(origin["source"]))
        assert archive["messages"][origin["original_index"]] == original["messages"][1]
    assert CORRECTION in json.dumps(data("recall")["messages"])
    data("switch", "main")
    assert data("recall") == original
    data("switch", "work")
    assert data("recall")["messages"][-1]["content"].strip() == answer
    report = {"client": hashlib.sha256(Path(binary).read_bytes()).hexdigest(),
              "automatic": automatic, "color": color,
              "cycles": samples, "answer": answer, "correct": answer == CODE,
              "controls": controls, "restored": True}
    (root / "result.json").write_text(json.dumps(report, indent=2))
    print(dest, "control matches", controls.count("712"), "/", len(controls),
          "decision", answer, "color", color, "retained", [r["visible"] for r in samples], flush=True)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline")
    parser.add_argument("candidate")
    parser.add_argument("output", type=Path)
    parser.add_argument("--reverse", action="store_true")
    parser.add_argument("--automatic", action="store_true",
                        help="force five overflows by tightening the input budget on each third call")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    comparisons = []
    for warm in [False, True]:
        out = args.output / ("long" if warm else "short")
        if args.reverse:
            new = run(args.candidate, out / "candidate", warm, args.automatic)
            base = run(args.baseline, out / "baseline", warm, args.automatic, baseline=True)
        else:
            base = run(args.baseline, out / "baseline", warm, args.automatic, baseline=True)
            new = run(args.candidate, out / "candidate", warm, args.automatic)
        comparisons.append((base, new))
        if warm:
            for report in [base, new]:
                assert all(row[side]["cache_n"] > 0 for row in report["cycles"]
                           for side in ("before", "after"))
    for base, new in comparisons:
        assert new["correct"] and all(r["visible"] for r in new["cycles"])
        assert new["controls"] == ["712"] * (15 if args.automatic else 14)
        paired = len(base["controls"])
        assert base["controls"] == new["controls"][:paired]
        assert "failed_cycle" in base or paired == len(new["controls"])
        print("paired control answers", paired, "/", len(new["controls"]))
        if args.automatic:
            assert new["color"].lower().strip(".") == "green"
