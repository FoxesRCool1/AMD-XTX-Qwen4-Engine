"""Start an isolated Rust fixture and drive it using real loopback sockets."""

import argparse
import concurrent.futures
import http.client
import json
import os
import socket
import subprocess
import time
from collections import Counter
from contextlib import closing
from pathlib import Path

from audit import verify_fixtures, verify_sdks
from cases import cases
from checks import fixtures
from report import begin, finish, read_lines, write_lines
from wire import chat, messages, require, verify

ROOT = Path(__file__).resolve().parents[2]
PATHS = {"chat": "/v1/chat/completions", "messages": "/v1/messages"}


def inventory(full):
    rows = list(cases())
    require(len(rows) == len({r["id"] for r in rows}) == 2304, "incomplete inventory")
    require(
        Counter((r["api"], r["wire"]) for r in rows)
        == {(a, w): 576 for a in PATHS for w in ("json", "sse")},
        "unbalanced matrix",
    )
    if not full:
        # Select *pairs* so every PR compares both encodings of the same script.
        selected = [r["id"] for r in rows if r["wire"] == "json"][::23]
        keys = set(selected) | {k.replace("/json/", "/sse/") for k in selected}
        rows = [r for r in rows if r["id"] in keys]
    for row in rows:
        row["requires"] = ["byte-vocabulary", "loopback", "scripted-worker"]
        if row["input"] == "image":
            row["requires"].append("image-preprocessing")
        if len(row["turns"]) == 2:
            a, b = row["turns"]
            a["worker"]["peer"] = b["request"]["seed"]
            b["worker"]["peer"] = a["request"]["seed"]
    return rows


def verify_worker(row, t, seen):
    require(seen["total"] > 0, seen)
    require(seen["max"] == t["request"]["max_tokens"], seen)
    require(seen["cache"] == (row["cache"] != "disabled"), seen)
    require(seen["budget"] == (4 if row["thinking"] == "budget" else None), seen)
    require(seen["images"] == int(row["input"] == "image"), seen)
    require(seen["marked"] == (row["tools"] == "error_result"), seen)


class Fixture:
    def __init__(self, port):
        self.port = port
        self.ids = set()

    def post(self, path, body):
        with closing(
            http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        ) as c:
            c.request(
                "POST", path, json.dumps(body), {"Content-Type": "application/json"}
            )
            r = c.getresponse()
            return r.status, r.headers, r.read().decode()

    def script(self, seed, script=None):
        data = {"seed": seed}
        if script is not None:
            data["script"] = script
        status, _, text = self.post("/fixture", data)
        require(status == 200, status, text)
        return json.loads(text)

    def wait(self, seed, field):
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            if self.script(seed).get(field):
                return
            time.sleep(0.002)
        raise TimeoutError((seed, field))

    def disconnect(self, path, req):
        body = json.dumps(req).encode()
        with socket.create_connection(("127.0.0.1", self.port), timeout=5) as conn:
            conn.sendall(
                f"POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {len(body)}\r\n\r\n".encode()
                + body
            )
            self.wait(req["seed"], "seen")
            if req["stream"]:
                data = b""
                while b"data: " not in data:
                    chunk = conn.recv(4096)
                    require(chunk and len(data) < 65536, "no SSE before disconnect")
                    data += chunk
                require(
                    b"200 OK" in data and b"event-stream" in data, "missing SSE headers"
                )
        self.wait(req["seed"], "cancelled")

    def send(self, path, turn):
        req = turn["request"]
        if turn["worker"]["disconnect"]:
            return self.disconnect(path, req)
        return self.post(path, req)

    def unique(self, value, prefix):
        require(
            isinstance(value, str)
            and value.startswith(prefix)
            and len(value) > len(prefix)
            and value not in self.ids,
            "bad or repeated ID",
            value,
        )
        self.ids.add(value)

    def exercise(self, row, pool):
        turns = row["turns"]
        for t in turns:
            self.script(t["request"]["seed"], t["worker"])
        pending = [pool.submit(self.send, PATHS[row["api"]], t) for t in turns]
        evidence = []
        for t, job in zip(turns, pending):
            response = job.result()
            script = self.script(t["request"]["seed"])
            seen = script["seen"]
            verify_worker(row, t, seen)
            if response is None:
                require(script["cancelled"] and t["worker"]["disconnect"], script)
                evidence.append({"seen": seen, "cancelled": True})
                continue
            status, headers, raw = response
            require(status == 200, status, raw[:400])
            streaming = row["wire"] == "sse"
            mime = "text/event-stream" if streaming else "application/json"
            require(headers.get_content_type() == mime, headers.get_content_type())
            request_id = headers["x-request-id"]
            self.unique(request_id, "req-")
            is_chat = row["api"] == "chat"
            result = (chat if is_chat else messages)(raw, streaming)
            self.unique(result["id"], "chatcmpl-" if is_chat else "msg_")
            for tool_id, _, _ in result["calls"]:
                self.unique(tool_id, "call_")
            verify(row, t, seen, result, request_id)
            evidence.append(
                {
                    "seen": seen,
                    "http": status,
                    "request_id": request_id,
                    "response": result,
                }
            )
        return evidence


def evaluate(rows, results):
    expected = {r["id"]: r for r in rows}
    require(len(expected) == len(rows) == len(results), "missing or duplicate rows")
    observed = set()
    ids = set()
    parity = {}
    for r in results:
        key = r["id"]
        require(
            key in expected and key not in observed, "unexpected or repeated ID", key
        )
        observed.add(key)
        require(r["status"] == "PASS" and r["level"] == "HTTP", r)
        row = expected[key]
        require(len(r["evidence"]) == len(row["turns"]), "missing client", key)
        for i, (t, e) in enumerate(zip(row["turns"], r["evidence"])):
            verify_worker(row, t, e["seen"])
            if t["worker"]["disconnect"]:
                require(
                    e.get("cancelled") is True and set(e) == {"cancelled", "seen"},
                    "disconnect",
                    key,
                )
            else:
                require(e.get("http") == 200 and "cancelled" not in e, "response", key)
                response = e["response"]
                verify(row, t, e["seen"], response, e["request_id"])
                for identifier in [
                    e["request_id"],
                    response["id"],
                    *(c[0] for c in response["calls"]),
                ]:
                    require(
                        identifier and identifier not in ids, "repeated ID", identifier
                    )
                    ids.add(identifier)
                # Compare wire formats only after proving identity and uniqueness.
                group = (key.replace("/sse/", "/json/"), i)
                normalized = {
                    k: response[k]
                    for k in ("text", "thinking", "usage", "reason", "sequence")
                }
                normalized["calls"] = [c[1:] for c in response["calls"]]
                normalized["diagnostics"] = {
                    k: v for k, v in response["crimson"].items() if k != "request_id"
                }
                require(
                    parity.setdefault(group, normalized) == normalized,
                    "JSON/SSE mismatch",
                    group,
                )


def drive(port, directory):
    fixture = Fixture(port)
    rows = read_lines(directory / "expected.jsonl")
    failures = 0
    with (
        concurrent.futures.ThreadPoolExecutor(2) as pool,
        (directory / "results.jsonl").open("x") as f,
    ):
        for row in rows:
            result = {"id": row["id"], "level": "HTTP"}
            try:
                result.update(evidence=fixture.exercise(row, pool), status="PASS")
            except (
                OSError,
                ValueError,
                TypeError,
                KeyError,
                IndexError,
                http.client.HTTPException,
            ) as exc:
                failures += 1
                result.update(status="FAIL", reason=repr(exc)[:800])
                if failures <= 5:
                    print(result, flush=True)
            print(json.dumps(result), file=f, flush=True)
    require(failures == 0, failures, "failed cases")
    evaluate(rows, read_lines(directory / "results.jsonl"))
    print(f"{len(rows)} HTTP cases passed", flush=True)
    if os.environ.get("CRIMSON_API_SDK_ROOT"):
        import clients

        clients.run(fixture, Path(os.environ["CRIMSON_API_SDK_ROOT"]), directory)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true")
    parser.add_argument("--sdk-root", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--fixture-port", type=int, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.fixture_port:
        return drive(args.fixture_port, Path(os.environ["CRIMSON_API_TEST_DIR"]))
    out = (args.out or ROOT / "target" / "api-compat" / str(time.time_ns())).resolve()
    out.mkdir(parents=True, exist_ok=False)
    rows = inventory(args.full)
    manifest = begin(ROOT, out, rows, args.full, bool(args.sdk_root))
    error = None
    try:
        execute(args, out, rows)
    except BaseException as e:
        error = type(e).__name__
        raise
    finally:
        finish(out, manifest, error)


def execute(args, out, rows):
    print(f"Testing {len(rows)} cases in {out}", flush=True)
    subprocess.run(
        ["python3", "-B", str(Path(__file__).with_name("test_matrix.py"))], check=True
    )
    fixtures(ROOT, out, write_lines)
    env = dict(
        os.environ,
        CRIMSON_API_TEST_DIR=str(out),
        CRIMSON_API_SDK_ROOT=str(args.sdk_root.resolve()) if args.sdk_root else "",
    )
    subprocess.run(
        [
            "cargo",
            "test",
            "--release",
            "--locked",
            "-p",
            "server",
            "--test",
            "http",
            "loopback::matrix_loopback",
            "--",
            "--exact",
            "--ignored",
            "--nocapture",
        ],
        cwd=ROOT,
        env=env,
        check=True,
    )
    evaluate(rows, read_lines(out / "results.jsonl"))
    verify_fixtures(out)
    if args.sdk_root:
        verify_sdks(out, True)


if __name__ == "__main__":
    main()
