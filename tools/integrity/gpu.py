"""Linux, one explicitly selected idle card. Never contact an existing server."""

import argparse
import contextlib
import hashlib
import http.client
import json
import os
import signal
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

CONTEXT = int(os.getenv("CTX", "131072"))
CHAT = "/v1/chat/completions"
HEALTH = "/health"
SERVER = Path(os.environ.get("SERVER", "target/release/amd-engine-server")).resolve()
CARD = Path(os.environ.get("CARD", "/sys/class/drm/card1/device"))
MODEL = Path(os.environ["AMD_ENGINE_MODEL"]).resolve(strict=True)
PROJ = MODEL.parent / "Qwen4-35B-A3B-mmproj-BF16.gguf"


def gpu():
    return int((CARD / "mem_info_vram_used").read_text())


def idle():
    if gpu() > 3 << 30:
        raise RuntimeError("GPU occupied, stopping")


def request(port, route=HEALTH, data=None, expected=200, raw=False):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=120)
    conn.request(
        "GET" if data is None else "POST",
        route,
        None if data is None else json.dumps(data),
        {"Content-Type": "application/json"},
    )
    response = conn.getresponse()
    if raw:
        assert response.status == expected
        return conn, response
    body = response.read()
    conn.close()
    assert response.status == expected, (route, response.status, body[:200])
    return json.loads(body)


def port_for_test():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def size(path):
    return sum(p.stat().st_size for p in path.rglob("*") if p.is_file())


def sample(proc, tmp):
    info = {}
    for line in (proc / "smaps_rollup").read_text().splitlines():
        if line.startswith(("Private_", "Rss:")):
            info[line.split(":")[0]] = int(line.split()[1]) * 1024
    descriptors = list((proc / "fd").iterdir())
    drm = [f for f in descriptors if str(f.readlink()).startswith("/dev/dri/")]
    return {
        "rss": info.pop("Rss"),
        "private": sum(info.values()),
        "card_vram": gpu(),
        "drm_fds": len(drm),
        "handles": len(descriptors),
        "threads": len(list((proc / "task").iterdir())),
        "temporary": size(tmp),
    }


@contextlib.contextmanager
def server(base=False, extra=(), ctx=CONTEXT, trace=None, swarm=False):
    idle()
    port = port_for_test()
    with tempfile.TemporaryDirectory() as home:
        tmp = Path(home)
        env = {
            "HOME": home,
            "TMPDIR": home,
            "XDG_CACHE_HOME": home,
            "XDG_CONFIG_HOME": home,
            "XDG_DATA_HOME": home,
            "PATH": os.environ["PATH"],
            "RAYON_NUM_THREADS": "6",
            "AMD_ENGINE_MODEL": str(MODEL),
            "AMD_ENGINE_DEVICE": os.environ["AMD_ENGINE_DEVICE"],
            "PF_MAX_TOK": "1024",
            "MESA_SHADER_CACHE_DISABLE": "true",
        }
        if swarm:
            env["AMD_SWARM"] = "on"
        args = [
            SERVER,
            "--host",
            "127.0.0.1",
            "--port",
            str(port),
            "--ctx",
            str(ctx),
            "--kv",
            "q8",
            "--seqs",
            "1",
            *extra,
        ]
        if not base:
            args += ["--offline"]
        if trace:
            args = [
                "strace",
                "-f",
                "-qq",
                "-yy",
                "-s",
                "256",
                "-o",
                str(trace),
                "-e",
                "trace=%network,%file",
                *args,
            ]
        start = time.monotonic()
        p = subprocess.Popen(args, env=env, cwd=tmp, start_new_session=True)
        proc = Path("/proc") / str(p.pid)
        try:
            if trace:
                children = proc / "task" / str(p.pid) / "children"
                while not children.read_text().strip() and time.monotonic() - start < 5:
                    time.sleep(0.01)
                proc = Path("/proc") / children.read_text().split()[0]
            while p.poll() is None and time.monotonic() - start < 45:
                try:
                    if request(port)["status"] == "ok":
                        break
                except ConnectionRefusedError:
                    time.sleep(0.02)
            else:
                raise RuntimeError("server failed to start")
            yield port, proc, tmp, round((time.monotonic() - start) * 1000, 2)
        finally:
            if p.poll() is None:
                with contextlib.suppress(ProcessLookupError):
                    os.kill(int(proc.name), signal.SIGTERM)
                try:
                    p.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    # Sample only our child. Keep the original 45-second bound.
                    print("slow shutdown", gpu(), file=sys.stderr)
                    for thread in (proc / "task").glob("*"):
                        with contextlib.suppress(OSError):
                            print(
                                thread.name,
                                (thread / "comm").read_text().strip(),
                                (thread / "wchan").read_text().strip(),
                                file=sys.stderr,
                            )
                    try:
                        p.wait(timeout=37)
                    except subprocess.TimeoutExpired:
                        os.killpg(p.pid, signal.SIGKILL)
                        p.wait()
                        raise
            assert p.returncode == 0, p.returncode
            assert not proc.exists()
            with socket.socket() as sock:
                sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
                sock.bind(("127.0.0.1", port))


def task(n=16, seed=1):
    return {
        "model": "amd-engine",
        "messages": [{"role": "user", "content": "List the first ten prime numbers."}],
        "max_tokens": n,
        "reasoning_effort": "off",
        "temperature": 0,
        "seed": seed,
        "cache_prompt": False,
    }


def answer(port, data=None):
    r = request(port, CHAT, data or task())
    text = r["choices"][0]["message"]["content"]
    assert text and text.strip() and r["timings"]["predicted_n"] > 0
    return dict(
        hash=hashlib.sha256(text.encode()).hexdigest(),
        **{
            k: r["timings"][k]
            for k in (
                "ttft_ms",
                "load_ms",
                "predicted_per_second",
                "predicted_n",
                "draft_n",
                "cache_n",
                "prompt_n",
            )
        },
    )


def emit(**row):
    print(json.dumps(row), flush=True)


def bench(base):
    with server(base) as (port, proc, tmp, start):
        emit(phase="startup", ms=start, **sample(proc, tmp))
        for i in range(6):
            data = task(128, max(i, 1))
            data.update(temperature=1.0, top_p=0.95, top_k=20)
            data["messages"][0]["content"] = (Path.cwd() / "copy.txt").read_text()
            del data["reasoning_effort"]
            result = request(port, CHAT, data)
            t = result["timings"]
            output = json.dumps(result["choices"][0]["message"], sort_keys=True)
            assert t["predicted_n"] > 0
            emit(
                phase="warm" if i else "cold_load",
                rep=i,
                hash=hashlib.sha256(output.encode()).hexdigest(),
                **{
                    k: t[k]
                    for k in (
                        "ttft_ms",
                        "load_ms",
                        "predicted_per_second",
                        "predicted_n",
                        "draft_n",
                        "cache_n",
                        "prompt_n",
                    )
                },
                **sample(proc, tmp),
            )


def cycles(number, base):
    with server(base) as (port, proc, tmp, _):
        for i in range(1, number + 1):
            idle()
            result = answer(port)
            assert request(port)["loaded"] and result["load_ms"] > 0
            assert request(port, "/unload", {})["ok"]
            time.sleep(1)
            assert not request(port)["loaded"]
            usage = sample(proc, tmp)
            emit(cycle=i, warmup=i <= 10, **result, **usage)
            assert usage["drm_fds"] == 0
            if not base:
                assert usage["rss"] < 1 << 30, "GGUF pages retained after unload"
            idle()


def starts(number):
    for i in range(1, number + 1):
        with server() as (port, _proc, _tmp, start):
            loaded = request(port)["loaded"]
            assert not loaded
        emit(start=i, loaded=loaded, ms=start, rebound=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "profile", choices=["base", "bench", "long", "starts", "calibrate"]
    )
    parser.add_argument("--count", type=int, default=100)
    args = parser.parse_args()
    if args.profile in ("base", "bench"):
        bench(args.profile == "base")
    elif args.profile == "starts":
        starts(args.count)
    else:
        cycles(args.count, args.profile == "calibrate")
