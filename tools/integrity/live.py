"""T01, T02, T07 and T11 against the real HTTP server. No trace leaves the fixture."""

import argparse
import os
import re
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from gpu import CHAT, MODEL, PROJ, answer, emit, gpu, request, sample, server, task


def trace_summary(trace, vision):
    attempts = mutations = reads = projector = device_misses = 0
    for line in trace.read_text(errors="replace").splitlines():
        # Inspect calls including failed attempts. No DNS, UDP or external
        # connect is expected even when the network is unavailable.
        outgoing = re.search(r"\b(connect|sendto|sendmsg|sendmmsg)\(", line)
        local = 'inet_addr("127.0.0.1")' in line and "htons(53)" not in line
        if outgoing and "sa_family=AF_INET" in line and not local:
            attempts += 1
        if re.search(r"socket\(AF_INET6?, SOCK_DGRAM", line):
            attempts += 1
        if ".gguf" in line and re.search(r"\bopen(at2?)?\(", line):
            reads += 1
            if PROJ.name in line:
                projector += 1
            assert "O_RDONLY" in line and "O_RDWR" not in line
        mutation = re.search(
            r"\b(creat|mkdir(at)?|rename(at2?)?|unlink(at)?|truncate|link(at)?|symlink(at)?)\(",
            line,
        ) or re.search(r"\bopen(at2?)?\(.*O_(CREAT|TRUNC|TMPFILE|WRONLY|RDWR)", line)
        # Character devices are not regular files. Probe failures count too.
        if '"/dev/udmabuf", O_RDWR) = -1 ENOENT' in line:
            device_misses += 1
            continue
        if mutation and not re.search(
            r'"(/dev/(dri/|null|zero|urandom)|/proc/|/sys/)', line
        ):
            mutations += 1
            print("unexpected filesystem call", line[:350], file=sys.stderr)
    assert reads and bool(projector) == vision, (reads, projector, vision)
    assert attempts == mutations == 0, (attempts, mutations)
    return {
        "external_attempts": attempts,
        "file_mutations": mutations,
        "missing_udmabuf_probes": device_misses,
        "gguf_opens": reads,
        "projector_opens": projector,
    }


def files():
    return {
        f.name: (
            f.stat().st_ino,
            f.stat().st_size,
            f.stat().st_mtime_ns,
            f.stat().st_mode,
        )
        for f in MODEL.parent.iterdir()
    }


def matrix():
    high = int(os.getenv("MATRIX_HIGH", "131072"))
    assert high in (98304, 131072)
    original = files()
    for path in [MODEL.parent, *MODEL.parent.iterdir()]:
        assert os.statvfs(path).f_flag & os.ST_RDONLY or not path.stat().st_mode & 0o222

    baseline = None
    with tempfile.TemporaryDirectory() as work:
        for i in range(12):
            ctx = 65536 if i >= 2 and i % 2 == 0 else high
            spec = 0 if i in (3, 4, 9, 10) else 2
            vision = i in (5, 6, 9, 10)
            options = ["--spec", str(spec)]
            if vision:
                options += ["--mmproj", str(PROJ)]
            trace = Path(work) / f"trace-{i}"
            with server(extra=options, ctx=ctx, trace=trace) as (port, proc, tmp, ms):
                meta = request(port, "/v1/models")["data"][0]["meta"]["engine"]
                assert meta["offline"] and meta["model_source"] == "AMD_ENGINE_MODEL"
                assert meta["ctx"] == ctx and meta["spec_depth"] == spec
                assert bool(meta["mmproj"]) == vision and meta["mtp_active"] == bool(
                    spec
                )
                result = answer(port)
                assert (result["draft_n"] > 0) == bool(spec)
                if i == 0:
                    baseline = result["hash"]
                if i == 1:
                    assert baseline == result["hash"]
                metrics = sample(proc, tmp)
                assert metrics["temporary"] == 0
            assert original == files()
            emit(
                test="T01" if i < 2 else "T02",
                run=i,
                ctx=ctx,
                spec=spec,
                vision=vision,
                ms=ms,
                **result,
                **metrics,
                **trace_summary(trace, vision),
            )
            trace.unlink()


def wait_until(check, timeout=30):
    end = time.monotonic() + timeout
    while not check():
        if time.monotonic() > end:
            raise TimeoutError("state transition")
        time.sleep(0.025)


def stream(port, route):
    body = task(48)
    body["stream"] = True
    conn, response = request(port, route, body, raw=True)
    data = response.read()
    conn.close()
    assert b"data:" in data
    if route == CHAT:
        assert b"[DONE]" in data and b"finish_reason" in data
    else:
        assert b"message_stop" in data and b"content_block_delta" in data
    return True


def cancel_load():
    # Stop while device arenas exist, before the first full upload finishes.
    with server(extra=["--preload"]) as (port, _proc, _tmp, _ms):
        wait_until(lambda: gpu() > 4 << 30)
        assert not request(port)["loaded"]
        start = time.monotonic()
    elapsed = time.monotonic() - start
    wait_until(lambda: gpu() < 3 << 30, timeout=3)
    emit(test="T06", preload_interrupted=True, stop_seconds=elapsed, rebound=True)


def races():
    with server(
        swarm=True,
        extra=[
            "--idle-unload",
            "2",
            "--unload-timeout",
            "45",
            "--host-cache-budget",
            "1",
            "--diagnostics",
        ],
    ) as (port, proc, tmp, _):
        result = answer(port)
        for route in [CHAT, "/v1/messages"]:
            assert stream(port, route)
        emit(test="T11", openai=True, anthropic=True)
        slow = task(4096)
        slow.update(stream=True, reasoning_effort="high")
        slow["messages"][0]["content"] = (
            "Count from one through two thousand, writing each integer."
        )
        conn, resp = request(port, CHAT, slow, raw=True)
        assert resp.readline()
        with ThreadPoolExecutor(max_workers=2) as pool:
            waiting = task(64)
            waiting.update(cache_prompt=True, swarm={"workflow": 1, "branch": "B"})
            queued = pool.submit(answer, port, waiting)
            wait_until(lambda: request(port)["pending"] >= 2)
            barrier = pool.submit(request, port, "/sleep", {})
            wait_until(lambda: request(port).get("asleep"))
            resp.close()
            conn.close()
            queued.result(timeout=60)
            assert barrier.result(timeout=60)["ok"]
        for route in [CHAT, "/v1/messages"]:
            refused = request(port, route, task(), 503)
            assert "engine_asleep" in refused["error"]["message"]
        time.sleep(2.2)
        assert not request(port)["loaded"] and request(port)["asleep"]
        assert not sample(proc, tmp)["drm_fds"]
        assert request(port, "/resume", {})["ok"]
        assert answer(port)["hash"] == result["hash"]
        wait_until(lambda: not request(port)["loaded"])
        assert answer(port)["hash"] == result["hash"]
        assert request(port, "/unload", {})["ok"]
        # No delay here. A previous real run observed 503 while the driver
        # was still retiring the preceding allocation after unload returned.
        assert answer(port)["hash"] == result["hash"]
        emit(test="T07", sleep=True, resume=True, idle=True, reload=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("profile", choices=["matrix", "races", "cancel-load"])
    profile = parser.parse_args().profile
    if profile == "matrix":
        matrix()
    elif profile == "cancel-load":
        cancel_load()
    else:
        races()
