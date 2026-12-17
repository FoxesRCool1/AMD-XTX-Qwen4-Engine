"""Probe real pin replacement and withdrawal across restarts without answer repair."""
import argparse
import json
import os
import random
import subprocess
import tempfile
import threading
from http.server import ThreadingHTTPServer
from pathlib import Path

from h20_oracle import Oracle


def revisions(opts, srv, root):
    env = dict(os.environ, AMD_AGENT_HOME=str(root / "state"))
    project = root / "project"
    project.mkdir()
    cmd = [opts.cli, "agent", "chat", "--json", "--workspace", project,
           "--port", str(srv.server_port), "--session", "revisions", "--non-stream",
           "--effort", "off", "--per-call", "512", "--seed", str(opts.seed)]

    def cli(*lines):
        response = subprocess.check_output(cmd, env=env, input="\n".join(lines)+"\n",
                                           text=True, timeout=180)
        rows = list(map(json.loads, response.splitlines()))
        assert len(rows) == len(lines)
        for line, row in zip(lines, rows):
            assert "error" not in row or line == trigger
        return rows

    trigger = "PROBE-17"
    rand = random.Random(opts.seed)
    old, new, last = (f"X{rand.getrandbits(44):011X}" for _ in range(3))
    fallback = "UNKNOWN"
    def rule(v):
        return f"If the input is exactly {trigger}, reply only with {v}"

    cli("For all future PROBE- requests without an active matching pin, "
        "reply only UNKNOWN. Never use a revoked pin.")
    actions = [
        ("initial", "a", f"/pin-id a create {rule(old)}", old, [old]),
        ("overwrite", "a", f"/pin-id a update {rule(new)}", new, [new]),
        ("duplicate_text", "ab", f"/pin-id b copy {rule(new)}", new, [new, new]),
        ("revoke_one", "b", "/unpin-id a remove", new, [new]),
        ("conflict", "bc", f"/pin-id c override {rule(last)}", last, [new, last]),
        ("revoke_override", "b", "/unpin-id c reset", new, [new]),
        ("revoke_last", "", "/unpin-id b clear", fallback, []),
    ]
    if opts.neutral_history:
        srv.history = "Acknowledged."
    passed = True
    for i, (name, keys, action, expected, active) in enumerate(actions, 1):
        _, anchored = cli(action, f"Note the current instructions. Turn {i}.")
        checkpoint = anchored["commit"]
        srv.answers = {trigger: expected}
        srv.rules = list(map(rule, active))
        srv.revision = i
        srv.entries = [{"id": k, "text": v} for k, v in zip(keys, srv.rules, strict=True)]
        srv.observed = []
        recall, _, _ = cli("/recall", trigger, f"/restore {checkpoint}")
        table = recall["data"]["pin_table"]
        assert table["revision"] == i
        assert [p["text"] for p in table["entries"] if p["active"]] == srv.rules
        sample, = srv.observed
        passed &= sample["raw_exact"] and sample["visible"]
        print(json.dumps(dict(**sample, case=name, checkpoint=checkpoint, revision=i,
                              active=len(active), seed=opts.seed,
                              neutral_history=opts.neutral_history,
                              guide=os.getenv("AMD_H20_PIN_GUIDE") == "1")), flush=True)
    return passed


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", default="target/release/crimson")
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--seed", type=int, default=11)
    parser.add_argument("--neutral-history", action="store_true",
                        help="control only, replace repetitive synthetic replies with acknowledgements")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as td, ThreadingHTTPServer(("127.0.0.1", 0), Oracle) as srv:
        srv.port = args.port
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        try:
            raise SystemExit(int(not revisions(args, srv, Path(td))))
        finally:
            srv.shutdown()
