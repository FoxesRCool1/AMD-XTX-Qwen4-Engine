"""One fixed development job, never a private suite. Run inside xtx.sh."""

import os
import sys
import time
import urllib.request
from json import load as load_response
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "decision"))
import plan
from adapters import gym, rust_agent
from common import CFG, checksum, digest, load, problems, write


def main(binary, dest, native, pair):
    if pair and (not native or pair not in {"fixed", "shadow"}):
        raise ValueError("paired checks require native")
    diagnostic = None
    if pair == "shadow":
        diagnostic = (
            Path(os.getenv("HARNESS_DIAGNOSTIC", "runs/decision/harness/diagnostic")),
            Path("runs/decision/assets"),
        )
    arm = "default" if pair else "high"
    out = Path("runs/decision/pilot")
    data = plan.read(out)
    task = next(t for t in data["tasks"] if t["split"] == "train")
    key = task["id"]
    visible = problems(data["cfg"])[key]
    assert digest(visible) == task["hash"]
    image = load(CFG / "images.json")[key]["image"]
    neg, pos = load(out / "controls" / (key + ".json"))
    assert neg["valid"] and pos["valid"] and not neg["resolved"] and pos["resolved"]
    dest.mkdir(parents=True, exist_ok=False)
    write(
        dest / "freeze.json",
        {
            "binary": checksum(binary),
            "task": task["hash"],
            "image": image,
            "server": checksum(
                binary if native else Path(os.environ["DECISION_SERVER"])
            ),
            "native": native,
            "arm": arm,
            "pair": pair,
            "bundle": checksum(diagnostic[0] / "manifest.json") if diagnostic else None,
            "seed": 11,
        },
    )
    if not native:
        with urllib.request.urlopen(
            "http://127.0.0.1:18971/unload", b"{}", timeout=30
        ) as resp:
            assert load_response(resp)["ok"]
    with gym.sandbox(image, visible["base_commit"]) as execute:
        start = time.monotonic()
        os.environ["AMD_AGENT_BINARY"] = str(binary.resolve())
        result = rust_agent.solve(
            visible["problem_statement"],
            arm,
            11,
            data["cfg"]["limits"],
            data["cfg"]["engine"],
            lambda *args: gym.tool(execute, *args),
            native=native,
            diagnostic=diagnostic,
        )
        result["seconds"] = time.monotonic() - start
        diff = gym.patch(execute)
        (dest / "workspace.diff").write_bytes(diff)
        write(dest / "execution.json", result)
    if pair:
        decisions = result["decisions"]
        if pair == "fixed" and decisions:
            raise ValueError("unexpected controller in fixed arm")
        if pair == "shadow" and not (
            len(decisions) == 1
            and decisions[0]["proposal"] in {"off", "low", "high"}
            and decisions[0]["applied"] is False
            and not decisions[0]["fallback"]
        ):
            raise ValueError("missing or invalid shadow observation")
    grade = gym.grade(problems(data["cfg"], grader=True)[key], image, diff)
    write(dest / "after.json", grade)
    print(result, len(diff), grade)


if __name__ == "__main__":
    main(
        Path(sys.argv[1]),
        Path(sys.argv[2]),
        "--native" in sys.argv[3:],
        sys.argv[4] if len(sys.argv) > 4 else None,
    )
