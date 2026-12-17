"""One real server per mode, started under tools/decision/xtx.sh."""

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "decision"))
from probe import post, probe


def verify(root, mode):
    meta = json.loads((root / "models").read_text())["data"][0]["meta"]["engine"]
    assert meta.get("decision_mode", "disabled") == mode
    probe(root)
    req = {
        "model": "amd-engine",
        "messages": [{"role": "user", "content": "Count."}],
        "max_tokens": 8,
    }
    assert post("v1/messages/count_tokens", req)["input_tokens"] > 0
    req["amd_decision"] = {"mode": "disabled"}
    assert post("v1/chat/completions", req)["usage"]["completion_tokens"] > 0
    log = (root / "server.log").read_text()
    assert "decision fallback" not in log and "decision failed" not in log
    # Only the initial default completion should reach the worker. All six
    # template previews, the count, explicit controls and opt-out bypass it.
    assert log.count("decision mode=shadow scope=request") == (mode == "shadow")
    assert "apply=true" not in log


if __name__ == "__main__":
    verify(Path(sys.argv[1]), sys.argv[2])
