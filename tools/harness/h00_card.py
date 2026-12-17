#!/usr/bin/env python3
"""Card measurements of one build state for todo/2026-12-16-h00.md (steps 03, 16, 29).

  python3 -B tools/harness/h00_card.py CHECKOUT OUT [--seeds 5] [--skip-parity]

Follows bench/PROTOCOL.md: one server at a time, clocks at `high`, cold prompts, seeds from 1. Refuses to
start beside a running model route or with more than 3 GiB of VRAM in use, and stops at the first kernel
message of the card driver. Never repeat a run after a reset without knowing its cause.

OUT gets endpoint.jsonl (speed and text hashes per seed), memory.jsonl (host and card memory in every
state of the server), parity.jsonl and logs. Card totals include the desktop.
"""

import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
import time
import urllib.request

PORT = 18090
URL = f"http://127.0.0.1:{PORT}"
CARD = pathlib.Path(os.environ.get("CARD", "/sys/class/drm/card1/device"))
PROMPTS = {
    "copy": 1307,
    "long": 19505,
    "reason": 407,
    "qwen-toolcall": 10542,
    "long80k": 65291,
    "long128k": 127998,
}
# As in tools/check-spec.sh: products, expert routing, then 2,400 tokens of windows against single steps.
PARITY = [
    ("matvec", "mv_unrolled_slots"),
    ("matvec", "mv_cols"),
    ("moe", "moe_cols"),
    ("window", "window_vs_steps"),
]


def card(name):
    return int((CARD / name).read_text())


def kernel(since):
    """Driver messages since the start. Anything here ends the run."""
    out = subprocess.run(
        ["journalctl", "-k", "--since", f"@{int(since)}", "--no-pager"],
        capture_output=True,
        text=True,
        check=False,
    ).stdout
    return [x for x in out.splitlines() if "amdgpu" in x.lower()]


def http(path, body=None, timeout=300):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(
        URL + path, data, {"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(request, timeout=timeout) as reply:
        return json.load(reply)


def sample(pid, state):
    proc = pathlib.Path(f"/proc/{pid}")
    rollup = dict(
        re.findall(
            r"^(\w+):\s+(\d+) kB", (proc / "smaps_rollup").read_text(), re.MULTILINE
        )
    )
    ticks = (proc / "stat").read_text().rsplit(")", 1)[1].split()
    mib = {
        k.lower() + "_mib": int(rollup[k]) >> 10
        for k in ("Rss", "Pss", "Anonymous", "Locked")
        if k in rollup
    }
    return {
        "state": state,
        **mib,
        "threads": len(list((proc / "task").iterdir())),
        "files": len(list((proc / "fd").iterdir())),
        "cpu_s": round((int(ticks[11]) + int(ticks[12])) / os.sysconf("SC_CLK_TCK"), 2),
        "card_vram_mib": card("mem_info_vram_used") >> 20,
        "card_gtt_mib": card("mem_info_gtt_used") >> 20,
        "health": http("/health", timeout=10),
    }


def serve(root, out, seeds, rows):
    server = root / "target/release/crimson-server"
    command = [
        server,
        "--port",
        str(PORT),
        "--offline",
        "--round-log",
        out / "rounds.jsonl",
    ]
    with (out / "server.log").open("wb") as log:
        process = subprocess.Popen(command, cwd=root, stdout=log, stderr=log)
        try:
            for _ in range(60):
                try:
                    http("/health", timeout=1)
                    break
                except OSError:
                    if process.poll() is not None:
                        sys.exit(f"the server did not start, see {out}/server.log")
                    time.sleep(0.5)

            def note(state):
                rows.append(sample(process.pid, state))
                print(json.dumps(rows[-1]), flush=True)

            note("started, not loaded")
            time.sleep(10)
            note("idle for 10 s, not loaded")
            for name, prompts in (
                ("short", list(PROMPTS)[:4]),
                ("deep", list(PROMPTS)[4:]),
            ):
                subprocess.run(
                    [
                        root / "target/release/bench-endpoint",
                        *(
                            "--url",
                            URL,
                            "--prompts",
                            ",".join(prompts),
                            "--seeds",
                            str(seeds),
                        ),
                        *(
                            "--expect-prompt-tokens",
                            ",".join(str(PROMPTS[p]) for p in prompts),
                        ),
                        *(
                            "--label",
                            f"H00 {name}",
                            "--out",
                            out / f"endpoint-{name}.jsonl",
                        ),
                    ],
                    cwd=root,
                    check=True,
                )
                note(f"loaded, after {name} prompts")
            time.sleep(10)
            note("loaded, idle for 10 s")
            http("/unload", {})
            note("unload confirmed")
            time.sleep(5)
            note("5 s after unload")
            ask = {
                "messages": [{"role": "user", "content": "Say hi."}],
                "max_tokens": 8,
                "temperature": 0,
            }
            start = time.monotonic()
            http("/v1/chat/completions", ask)
            note(f"reloaded by a request in {time.monotonic() - start:.1f} s")
            http("/sleep", {})
            note("asleep")
        finally:
            process.terminate()
            rows.append({"state": "stopped", "exit": process.wait(60)})
    time.sleep(3)
    rows[-1]["card_vram_mib"] = card("mem_info_vram_used") >> 20


def parity(root, out, rows):
    env = {**os.environ, "WIN_N": "2400"}
    env.pop("WIN_ONES", None)
    for binary, test in PARITY:
        log = out / f"parity-{test}.log"
        start = time.monotonic()
        with log.open("wb") as file:
            code = subprocess.run(
                [
                    "cargo",
                    "test",
                    "--locked",
                    "--offline",
                    "--release",
                    "-p",
                    "engine",
                    "--test",
                    binary,
                ]
                + ["--", test, "--exact", "--ignored", "--nocapture"],
                cwd=root,
                env=env,
                stdout=file,
                stderr=file,
                check=False,
            ).returncode
        # A filter that matches nothing also exits with 0.
        ran = "1 passed" in log.read_text(errors="replace")
        rows.append(
            {
                "test": f"{binary}::{test}",
                "passed": code == 0 and ran,
                "seconds": round(time.monotonic() - start, 1),
            }
        )
        print(json.dumps(rows[-1]), flush=True)
        if not rows[-1]["passed"]:
            break
        time.sleep(2)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("checkout", type=pathlib.Path)
    parser.add_argument("out", type=pathlib.Path)
    parser.add_argument("--seeds", type=int, default=5)
    parser.add_argument("--skip-parity", action="store_true")
    args = parser.parse_args()
    root, out = args.checkout.resolve(), args.out.resolve()
    if not os.environ.get("AMD_ENGINE_INHIBIT"):
        os.environ["AMD_ENGINE_INHIBIT"] = "1"
        os.execvp(
            "systemd-inhibit",
            [
                "systemd-inhibit",
                "--what=idle:sleep",
                "--why=GPU benchmark",
                sys.executable,
                "-B",
                *sys.argv,
            ],
        )
    route = subprocess.run(
        ["systemctl", "--user", "is-active", "--quiet", "llama-swap.service"],
        check=False,
    )
    if route.returncode == 0:
        sys.exit("a model route is running: `llm down` first")
    if card("mem_info_vram_used") > 3 << 30:
        sys.exit("more than 3 GiB of VRAM in use: free the card first")
    unset = [
        k
        for k in os.environ
        if k.startswith(("PF_", "KV_", "AMD_H20_", "AMD_DECISION", "AMD_ENGINE_NGRAM"))
    ]
    for key in unset:
        del os.environ[key]
    out.mkdir(parents=True)
    commit = subprocess.run(
        ["git", "rev-parse", "HEAD"],
        cwd=root,
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()
    build = [
        "cargo",
        "build",
        "--locked",
        "--offline",
        "--release",
        "-p",
        "server",
        "-p",
        "benchrun",
        "--bins",
    ]
    subprocess.run(build, cwd=root, check=True)
    level = (CARD / "power_dpm_force_performance_level").read_text().strip()
    start = time.time()
    memory, checks = (
        [{"commit": commit, "desktop_vram_mib": card("mem_info_vram_used") >> 20}],
        [],
    )
    try:
        if level != "high":
            subprocess.run(
                ["systemctl", "start", "amdgpu-perf-high.service"], check=True
            )
        serve(root, out, args.seeds, memory)
        if not (messages := kernel(start)) and not args.skip_parity:
            parity(root, out, checks)
            messages = kernel(start)
    finally:
        if level != "high":
            subprocess.run(
                ["systemctl", "stop", "amdgpu-perf-high.service"], check=False
            )
        (out / "memory.jsonl").write_text("".join(json.dumps(r) + "\n" for r in memory))
        (out / "parity.jsonl").write_text("".join(json.dumps(r) + "\n" for r in checks))
        (out / "kernel.log").write_text("\n".join(kernel(start)) or "none\n")
    print(f"kernel messages: {len(messages)}, {time.time() - start:.0f} s")
    sys.exit(bool(messages) or not all(c["passed"] for c in checks))


if __name__ == "__main__":
    main()
