"""Reissue C's exact-answer misses and replay the response through the CLI decoder."""

import json
import os
import subprocess
import threading
from http.server import ThreadingHTTPServer
from pathlib import Path

from h00_29_measure import BUILDS, CLIS, ROOT, emit, events, verify
from h00_29_quality import PLAN, ask
from h00_29_tasks import digest, internal
from h00_lab import Lab
from h20_probe import Probe, call


class Capture(Probe):
    def forward(self, body):
        response = call(self.server.port, self.path, body)
        raw = response.read()
        if self.path == "/v1/chat/completions":
            self.server.frames.append(json.loads(raw))
        self.send_response(response.status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)


def replay(case, frame, live, public):
    (choice,) = frame["choices"]
    with Lab() as lab:
        record = lab.root / "replay.json"
        record.write_text(json.dumps([frame]))
        cmd = [
            CLIS["C"],
            "agent",
            "run",
            "--json",
            "--replay",
            record,
            "--no-tools",
            "--mode",
            "read-only",
            "--non-stream",
            "--seed",
            "11",
            "--effort",
            "off",
            "--tokens",
            "96",
            "--per-call",
            "96",
            "--rounds",
            "1",
            case.prompt,
        ]
        result = subprocess.run(
            cmd,
            cwd=lab.project,
            env=lab.env,
            text=True,
            capture_output=True,
            timeout=10,
            check=False,
        )
        rejected = "template or tokenizer changed during generation" in result.stderr
        same = (
            (result.returncode != 0 and "incomplete response (length)" in result.stderr)
            if choice["finish_reason"] == "length"
            else (
                result.returncode == 0
                and digest(json.loads(result.stdout)["data"]["answer"])
                == digest(public)
                == live["result"]
            )
        )
        tools = sum(k == "tool_start" for k, v in events(lab))
    return same, rejected, tools


def audit(case, original, observer):
    observer.frames = []
    with Lab() as lab:
        live = ask(lab, observer.server_port, "C", case, 96, 30)
    (frame,) = observer.frames
    (choice,) = frame["choices"]
    message = choice["message"]
    if message.get("tool_calls"):
        raise ValueError("tool in text response")
    public = message.get("content") or ""
    raw_same, rejected, tools = replay(case, frame, live, public)
    # Replay estimates prompt size without the live model tokenizer. Keep
    # every response byte and the output accounting. Omit only the input
    # count that belongs to a different tokenizer.
    normalized = frame | {"usage": dict(frame["usage"])}
    reported = normalized["usage"].pop("prompt_tokens")
    same, _, extra = replay(case, normalized, live, public)
    tools += extra
    repeated = (
        original["result"] == live["result"] and original["reason"] == live["reason"]
    )
    reason = (
        "length"
        if choice["finish_reason"] == "length"
        else (
            "expected text embedded"
            if case.answer in public
            else "expected text absent"
        )
    )
    emit(
        case=case.key,
        profile="35B engine + replay",
        seed=11,
        build=BUILDS["C"],
        result=digest(public),
        reason=reason,
        finish=choice["finish_reason"],
        generated=frame["usage"]["completion_tokens"],
        reproduced=repeated,
        raw_match=raw_same,
        raw_input_mismatch=rejected,
        reported_input=reported,
        decoder_match=same,
        tool_calls=tools,
        status="PASS"
        if (raw_same or rejected) and same and repeated and not tools
        else "FAIL",
    )


if __name__ == "__main__":
    verify()
    if Path(os.environ["DECISION_SERVER"]).absolute() != ROOT / "server":
        raise RuntimeError("expected guarded worker")
    rows = {
        r["case"]: r
        for r in map(json.loads, PLAN.with_name("C.jsonl").read_text().splitlines())
    }
    with ThreadingHTTPServer(("127.0.0.1", 0), Capture) as proxy:
        proxy.port = 18971
        threading.Thread(target=proxy.serve_forever, daemon=True).start()
        try:
            for case in internal():
                if rows[case.key]["status"] == "FAIL":
                    audit(case, rows[case.key], proxy)
        finally:
            proxy.shutdown()
