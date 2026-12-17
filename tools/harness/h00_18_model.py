"""Offline MA03 check. Read this GGUF's own metadata and test a private CPU chat server."""

import argparse
import hashlib
import http.client
import json
import socket
import subprocess
import sys
import time
from pathlib import Path

from h00_lab import Lab

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ggufdump import rd, rstr, rval


def metadata(path):
    report = {}
    with path.open("rb") as f:
        assert f.read(4) == b"GGUF" and rd(f, "I") == 3
        rd(f, "Q")
        for _ in range(rd(f, "Q")):
            key, kind = rstr(f), rd(f, "I")
            start = f.tell()
            value = rval(f, kind)
            if key == "tokenizer.chat_template":
                report["template_sha256"] = sha(value.encode())
            elif key in (
                "tokenizer.ggml.tokens",
                "tokenizer.ggml.merges",
                "tokenizer.ggml.token_type",
            ):
                size = f.tell() - start
                f.seek(start)
                report[key + "_sha256"] = sha(f.read(size))
            elif (
                key
                in (
                    "general.name",
                    "general.architecture",
                    "general.file_type",
                    "tokenizer.ggml.model",
                    "tokenizer.ggml.pre",
                )
                or key.endswith(
                    (
                        "_token_id",
                        "_bos_token",
                        "_eos_token",
                        ".context_length",
                        ".block_count",
                    )
                )
                or ".rope." in key
            ):
                report[key] = value
        f.seek(0)
        report["weights_sha256"] = hashlib.file_digest(f, "sha256").hexdigest()
    return report


def sha(data):
    return hashlib.sha256(data).hexdigest()


def request(port, route, body=None):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
    try:
        conn.request(
            "GET" if body is None else "POST",
            route,
            None if body is None else json.dumps(body),
            {"Content-Type": "application/json"},
        )
        res = conn.getresponse()
        assert res.status == 200, (route, res.status, res.read()[:200])
        return json.load(res)
    finally:
        conn.close()


def run(args, lab, port):
    # Wait for the worker itself. No polling of any shared server.
    until = time.monotonic() + 90
    while time.monotonic() < until:
        assert args.process.poll() is None, "local CPU server exited"
        try:
            if request(port, "/health").get("status") == "ok":
                break
        except (OSError, AssertionError):
            pass
        time.sleep(0.1)
    else:
        raise TimeoutError("local CPU server did not start")
    meta = request(port, "/v1/models")["data"][0]
    props = request(port, "/props")
    assert meta["id"] == "ma03-local" and meta["meta"]["n_ctx"] == 4096
    turn = json.loads(
        (
            Path(__file__).resolve().parents[2] / "crates/agent/tests/ma03/turn.json"
        ).read_text()
    )
    text = {"model": meta["id"], "messages": turn["messages"][:4]}
    prompt = request(port, "/apply-template", text)["prompt"]
    ids = request(
        port,
        "/tokenize",
        {"content": prompt, "parse_special": True, "add_special": False},
    )["tokens"]
    assert prompt.count("Grüße") == 1 and prompt.count("Behalte") == 1 and ids
    if args.calibrate:
        from h00_20_calibration import measure

        report = measure(
            args.cli.resolve(), lab, ["--adapter", "messages", "--port", str(port)]
        )
        assert report["performance"]["resident"] is None
        print(
            json.dumps(
                {
                    "case": "messages-calibration",
                    "status": "PASS",
                    "backend": props["build_info"],
                    "quantization": meta["meta"]["ftype"],
                    "cpu": next(
                        line.split(":", 1)[1].strip()
                        for line in Path("/proc/cpuinfo").read_text().splitlines()
                        if line.startswith("model name")
                    ),
                    "server_peak_kib": int(
                        next(
                            line.split()[1]
                            for line in Path(f"/proc/{args.process.pid}/status")
                            .read_text()
                            .splitlines()
                            if line.startswith("VmHWM:")
                        )
                    ),
                    **report,
                }
            ),
            flush=True,
        )
    cmd = [
        args.cli.resolve(),
        "agent",
        "run",
        "--adapter",
        "messages",
        "--port",
        str(port),
        "--per-call",
        "96",
        "--non-stream",
        "--json",
        "--seed",
        "11",
        "Reply with just the word MAPLE without using tools.",
    ]
    done = subprocess.run(
        cmd, env=lab.env, cwd=lab.project, capture_output=True, timeout=120, check=False
    )
    assert done.returncode == 0, (done.stderr[-400:], done.stdout[-400:])
    answer = json.loads(done.stdout)["data"]["answer"]
    assert answer.strip() == "MAPLE", answer[:100]
    return {
        "backend": props["build_info"],
        "ctx": 4096,
        "quantization": meta["meta"]["ftype"],
        "template_sha256": sha(props["chat_template"].encode()),
        "prompt_sha256": sha(prompt.encode()),
        "ids_sha256": sha(json.dumps(ids).encode()),
        "tokens": len(ids),
        "result": sha(answer.encode()),
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("model", type=Path)
    parser.add_argument("--cli", type=Path)
    parser.add_argument("--server", type=Path)
    parser.add_argument("--calibrate", action="store_true")
    args = parser.parse_args()
    if bool(args.cli) != bool(args.server):
        parser.error("pass --server and --cli together")
    info = metadata(args.model)
    print(json.dumps({"case": "gguf", "status": "PASS", "profile": info}), flush=True)
    if not args.server:
        return
    start = time.monotonic()
    with Lab() as lab, socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
        sock.close()
        cmd = [
            args.server.resolve(),
            "-m",
            args.model.resolve(),
            "--offline",
            "--no-webui",
            "--host",
            "127.0.0.1",
            "--port",
            str(port),
            "--alias",
            "ma03-local",
            "--device",
            "none",
            "-ngl",
            "0",
            "-t",
            "8",
            "-np",
            "1",
            "-c",
            "4096",
            "--no-warmup",
            "--reasoning",
            "off",
        ]
        with subprocess.Popen(
            cmd,
            cwd=lab.project,
            env=lab.env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        ) as proc:
            args.process = proc
            try:
                result = run(args, lab, port)
            finally:
                proc.terminate()
                try:
                    proc.wait(10)
                except subprocess.TimeoutExpired:
                    proc.kill()
    assert result["template_sha256"] == info["template_sha256"]
    # Pinned to this GGUF and this independently installed reference renderer.
    if (
        info["weights_sha256"]
        == "322e194ff79741c7baa497c240f677f54b201b0efab44ca8e50f122b39123482"
        and result["backend"] == "b12980-a4e5552db"
    ):
        assert (
            result["prompt_sha256"]
            == "68e2f1577448e305b63131ada2b1950c54f82b1b4aa79d97b91deccb9828c99f"
        )
        assert (
            result["ids_sha256"]
            == "332268b3885b506dd40f48e321a200ad2005c9659630a7e82d7583dfabe84677"
        )
    print(
        json.dumps(
            {
                "case": "messages-cpu",
                "status": "PASS",
                "profile": info["general.name"],
                "build": sha(args.cli.read_bytes()),
                "seed": 11,
                "wall_ms": round((time.monotonic() - start) * 1000),
                **result,
            }
        )
    )


if __name__ == "__main__":
    main()
