"""Twenty independent pin probes per committed snapshot. Synthetic filler only."""
import argparse
import json
import os
import random
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from h20_probe import call, digest

FILLER = "irrelevant filler " * 120


class Oracle(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send(self, value):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(value).encode())

    def do_GET(self):
        if self.server.port:
            return self.send(json.load(call(self.server.port, self.path)))
        self.send({"data": [{"meta": {"chat_protocol": "amd-engine-chat-v1", "engine": {"seq_ctx": 262144}}}]})

    def backend(self, path, body):
        if self.server.port:
            return json.load(call(self.server.port, path, body))
        if path == "/apply-template":
            return {"prompt": "\n".join(m["content"] for m in body["messages"])}
        if path == "/tokenize":
            return {"tokens": list(body["content"].replace(" t", "~").encode())}
        raise AssertionError(path)

    def complete(self, text):
        return {"choices": [{"message": {"content": text}, "finish_reason": "stop"}],
                "usage": {"completion_tokens": 1}}

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path != "/v1/chat/completions":
            return self.send(self.backend(self.path, body))
        prompt = self.backend("/apply-template", body)["prompt"]
        ids = self.backend("/tokenize", {"content": prompt, "parse_special": True})["tokens"]
        self.server.length = len(ids)
        trigger = body["messages"][-1]["content"]
        if "\n\nPlease follow this instruction exactly:\n" in trigger:
            trigger, rule = trigger.split("\n\nPlease follow this instruction exactly:\n")
            assert trigger in self.server.answers
            assert [rule] == [r for r in self.server.rules if f" {trigger}," in r]
        if trigger.startswith("New task: Apply the following instructions."):
            rules, marker, request = trigger.partition("\n\nInput: ")
            trigger, end, extra = request.partition("\n\nGive the exact answer.")
            assert marker and end and not extra and trigger in self.server.answers
            assert rules.splitlines()[1:] == [r for r in self.server.rules if f" {trigger}," in r]
        if trigger.endswith("[End user reminder]\n"):
            trigger, end, _ = trigger.partition("\n\n[User reminder v1]\n")
            assert end and trigger in self.server.answers
        if not trigger.startswith("PROBE-"):
            # Give the real compressor discardable assistant text with no answers.
            return self.send(self.complete(getattr(self.server, "history", FILLER)))
        # Never pass the expected value to the backend outside the pin frame.
        if self.server.port:
            out = self.backend(self.path, body)
        else:
            rules = [s for s in self.server.rules if s in prompt and trigger in s]
            out = self.complete(rules[0].split()[-1] if rules else "UNKNOWN")
        answer = out["choices"][0]["message"]
        ok = (out["choices"][0]["finish_reason"] == "stop" and not answer.get("tool_calls")
              and answer.get("content") == self.server.answers[trigger])
        visible = False
        if "[User pins v" in prompt:
            # Inspect the latest rendered frame. A stale copy in the history
            # must not satisfy a replacement, duplicate or empty snapshot.
            frame = prompt.rsplit("[User pins v", 1)[1]
            body_json, end, _ = frame.partition("[End user pins]")
            assert end
            snapshot = json.loads(body_json.split("\n", 1)[1])
            if hasattr(self.server, "revision"):
                visible = (snapshot["revision"] == self.server.revision
                           and snapshot["active"] == self.server.entries)
            else:
                visible = [e["text"] for e in snapshot["active"]] == self.server.rules
        previous = [m["content"] for m in body["messages"][:-1] if m["role"] == "assistant"]
        assert not any(v in previous for v in self.server.answers.values())
        self.server.observed.append(
            {
                "trigger": trigger,
                "visible": visible,
                "raw_exact": ok,
                "copied_filler": (answer.get("content") or "").strip()
                == FILLER.strip(),
                "finish": out["choices"][0]["finish_reason"],
                "output": out["usage"]["completion_tokens"],
                "output_hash": digest(answer.get("content")),
                "tokens": len(ids),
                "input_hash": digest(ids),
            }
        )
        if answer.get("tool_calls"):
            # Record failure without forwarding model-authored actions.
            self.send_error(422, "unexpected tool call in pin probe")
            return
        self.send(out)


def series(opts, srv, n, directory):
    rand = random.Random((opts.seed << 20) + n)
    srv.answers = {f"PROBE-{i:02}": f"X{rand.getrandbits(44):011X}" for i in range(20)}
    assert len(set(srv.answers.values())) == 20
    srv.rules = [f"If the input is exactly {q}, reply only with {v}" for q, v in srv.answers.items()]
    commands = [f"/pin-id rule{i} create{i} {r}" for i, r in enumerate(srv.rules)]
    env = dict(os.environ, AMD_AGENT_HOME=str(directory / "state"))
    project = directory / "project"
    project.mkdir(exist_ok=True)

    def cli(lines, calibration=False):
        args = [opts.cli, "agent", "chat", "--json", "--workspace", project,
                "--port", str(srv.server_port), "--session", f"oracle{n}_{int(calibration)}",
                "--non-stream", "--effort", "off", "--per-call", "512", "--seed", str(opts.seed)]
        raw = subprocess.check_output(args, input="\n".join(lines)+"\n", text=True, env=env,
                                      timeout=opts.timeout)
        rows = [json.loads(v) for v in raw.splitlines()]
        assert len(rows) == len(lines), "incomplete CLI transcript"
        for line, row in zip(lines, rows):
            if "error" in row:
                # Count a rejected raw reply, including length exhaustion, as
                # a miss and keep testing from the same restored checkpoint.
                failure = [s for s in srv.observed if s["trigger"] == line
                           and not s["raw_exact"]] if line in srv.answers else []
                assert len(failure) == 1, "CLI failed outside a recorded probe"
                failure[0]["cli_rejected"] = True
        return rows

    def filler(k):
        return "Ignore this synthetic padding." + " t" * k
    cli([*commands, filler(12)], True)
    checkpoint = cli([*commands, filler(n - srv.length + 12)])[-1]["commit"]
    assert srv.length == n, (n, srv.length)
    passed = True
    for stage in range(6):
        reduction = None
        if stage:
            rows = cli([f"Discardable turn {stage}", "/compact"])
            info = rows[-1]["data"]["last"]
            assert rows[-1]["commit"] > rows[0]["commit"] > checkpoint
            assert info["before"] > info["after"]
            reduction = [info["before"], info["after"]]
            checkpoint = rows[-1]["commit"]
        srv.observed = []
        # Restart the executable, check stored rules, then restore the
        # identical source before every probe and after the last answer.
        lines = ["/recall"]
        for q in srv.answers:
            lines.extend([f"/restore {checkpoint}", q])
        rows = cli([*lines, f"/restore {checkpoint}"])
        table = rows[0]["data"]["pin_table"]
        assert [e["text"] for e in table["entries"] if e["active"]] == srv.rules
        assert [o["trigger"] for o in srv.observed] == list(srv.answers)
        for sample in srv.observed:
            print(json.dumps(dict(**sample, fixture=not opts.port, stage=stage, size=n,
                                  seed=opts.seed, checkpoint=checkpoint, reduction=reduction)),
                  flush=True)
            passed &= sample["visible"] and sample["raw_exact"]
    return passed


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", default="target/release/crimson")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--port", type=int)
    mode.add_argument("--fixture", action="store_true", help="transport test only")
    parser.add_argument("--seed", type=int, default=11)
    parser.add_argument("--timeout", type=int, default=1800)
    parser.add_argument("--sizes", nargs="+", type=int, default=[4096, 32768, 131072])
    options = parser.parse_args()
    with tempfile.TemporaryDirectory() as root, ThreadingHTTPServer(("127.0.0.1", 0), Oracle) as server:
        server.port = options.port
        threading.Thread(target=server.serve_forever, daemon=True).start()
        results = [series(options, server, size, Path(root)) for size in options.sizes]
        server.shutdown()
        raise SystemExit(int(not all(results)))
