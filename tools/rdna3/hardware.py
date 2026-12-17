"""One supervised matrix variant, with an explicit Vulkan index and matching DRM card."""
import argparse
import contextlib
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import threading
import time
import urllib.error
import urllib.request

import device_tests
import supervise
from supervise import FAULT
from manifest import command, digest

CARDS = {"R9700": "R9700", "XT": "7900 XT", "N32": "7800 XT",
         "XTX": "7900 XTX", "C20": "7900 XTX", "C16": "7900 XTX"}
SHARDS = ("9ac1d6d207656af457571f7acd06896f0af1a71c40cd14ea1c99d2c1d2bd1832",
          "419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4")


def arguments():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--case", required=True, help="e.g. R9700-02 or XT-04")
    p.add_argument("--profile", required=True, choices=["stock", "manual", "auto"])
    p.add_argument("--phase", required=True, choices=["plan", *device_tests.CASES, "refuse", "greedy", "reason",
                                                       "short", "long80k", "long128k", "long250k"])
    p.add_argument("--device", type=int, required=True)
    p.add_argument("--card", required=True, help="DRM cardN identified by the operator")
    p.add_argument("--model", type=Path, required=True, help="stock first shard")
    p.add_argument("--server", type=Path, default=Path("target/release/crimson-server"))
    p.add_argument("--client", type=Path, default=Path("target/release/bench-endpoint"))
    p.add_argument("--load-test", "--test-binary", type=Path, help="Cargo test executable for this phase")
    p.add_argument("--ctx", type=int, choices=[16384, 65536, 98304, 131072, 262144], default=65536)
    p.add_argument("--plan-spec", type=int, choices=[0, 2], help="draft depth for --phase plan")
    p.add_argument("--chunk", type=int, choices=[1024, 2048])
    p.add_argument("--cap-mib", type=int)
    p.add_argument("--layers", type=int, choices=range(41))
    p.add_argument("--order", help="comma-separated result from order.py --csv")
    p.add_argument("--port", type=int, default=18231)
    p.add_argument("--reference", type=Path, help="directory of a matched greedy control")
    p.add_argument("--text-only", action="store_true", help="greedy output hashes for an uninstrumented server")
    p.add_argument("--out", type=Path, required=True, help="new directory")
    p.add_argument("--run", action="store_true", required=True, help="actually use the idle device")
    a = p.parse_args()
    if not 1 <= a.port <= 65535:
        p.error("port must be 1 through 65535")
    a.family = a.case.split("-")[0]
    if a.family not in CARDS or not re.fullmatch(r"[A-Z0-9]+-[0-9]{2}b?", a.case):
        p.error("unknown case or card family")
    if not re.fullmatch(r"card[0-9]+", a.card) or a.device < 0:
        p.error("need cardN and a nonnegative Vulkan device index")
    if (a.layers is not None) != (a.profile == "manual"):
        p.error("only manual placement takes --layers and it is required")
    if a.phase in device_tests.CASES and (a.load_test is None or a.ctx != 65536):
        p.error("engine tests require --test-binary and --ctx 65536")
    cap = {"C20": 20480, "C16": 16384}.get(a.family)
    if a.plan_spec is not None and a.phase != "plan":
        p.error("--plan-spec requires --phase plan")
    if a.phase == "refuse":
        if a.profile != "auto" or a.family not in ("C20", "C16", "R9700"):
            p.error("refusal needs auto placement on a diagnostic profile")
        cap = 1
    if cap and a.cap_mib not in (None, cap):
        p.error("cap disagrees with case")
    if a.cap_mib is not None and (a.cap_mib <= 0 or a.family not in ("C20", "C16", "R9700")):
        p.error("use a positive test cap only on a matching diagnostic profile")
    a.cap_mib = a.cap_mib or cap
    if a.phase.startswith("long") and a.ctx < {"long80k": 98304, "long128k": 131072,
                                               "long250k": 262144}[a.phase]:
        p.error("context too small")
    if (a.reference or a.text_only) and a.phase != "greedy":
        p.error("--reference and --text-only are for the greedy phase")
    if a.phase in ("plan", *device_tests.CASES, "greedy", "reason", "refuse") and a.chunk is None:
        a.chunk = 2048 if a.family == "XTX" else 1024
    if a.order and a.profile == "stock":
        p.error("stock profile cannot change the layer order")
    if a.order is not None:
        ids = a.order.split(",")
        if not all(i.isdecimal() for i in ids) or sorted(map(int, ids)) != list(range(40)):
            p.error("order must be a permutation of all 40 blocks")
    return a


def read(path):
    try:
        return path.read_text().strip()
    except OSError:
        return None


def check_card(a, env, d):
    devices = subprocess.check_output([a.server, "--list-devices"], env=env, text=True)
    name = next((line for line in devices.splitlines() if line.startswith(f"{a.device}: ")), "")
    if not re.search(r"\b" + CARDS[a.family] + r"\b.*\(RADV ", name):
        raise RuntimeError(f"Vulkan selection does not match case: {name}")
    if read(d / "vendor") != "0x1002":
        raise RuntimeError("expected an AMD DRM device")
    # Match the Vulkan bus address to the selected sysfs node, even for two identical cards.
    vk = subprocess.check_output(["vulkaninfo"], env=env, text=True, stderr=subprocess.DEVNULL)
    gpu = re.search(rf"^GPU{a.device}:\s*$(.*?)(?=^GPU\d+:\s*$|\Z)", vk, re.S | re.M)
    fields = dict(re.findall(r"\b(pciDomain|pciBus|pciDevice|pciFunction)\s*=\s*(0[xX][a-fA-F0-9]+|\d+)",
                             gpu[1] if gpu else ""))
    if len(fields) != 4:
        raise RuntimeError("cannot match Vulkan PCI address")
    pci = "%04x:%02x:%02x.%x" % tuple(int(fields[k], 16 if fields[k].lower().startswith("0x") else 10) for k in
                                      ("pciDomain", "pciBus", "pciDevice", "pciFunction"))
    if d.resolve().name != pci:
        raise RuntimeError(f"Vulkan device at {pci} does not match {d}")
    return name, pci


def idle(d):
    used = int((d / "mem_info_vram_used").read_text())
    if used > 2400 << 20:
        raise RuntimeError(f"VRAM in use {used} bytes, test refused")
    # A loaded worker can be fully evicted from VRAM during an idle period.
    gtt = read(d / "mem_info_gtt_used")
    if gtt is not None and int(gtt) >= 8 << 30:
        raise RuntimeError(f"large GTT allocation ({gtt} bytes), check for a resident model")
    return used


@contextlib.contextmanager
def process(cmd, env, log, d, peaks):
    idle(d)
    with log.open("x") as f:
        proc = subprocess.Popen(cmd, env=env, stdout=f, stderr=subprocess.STDOUT)
        done = threading.Event()

        def sample():
            while not done.is_set():
                status = read(Path(f"/proc/{proc.pid}/status")) or ""
                rss = re.search(r"VmHWM:\s+(\d+)", status)
                for k, v in (("rss", int(rss[1]) * 1024 if rss else None),
                             ("vram", read(d / "mem_info_vram_used")),
                             ("gtt", read(d / "mem_info_gtt_used"))):
                    if v is not None:
                        peaks[k] = max(peaks.get(k, 0), int(v))
                done.wait(.25)

        monitor = threading.Thread(target=sample, daemon=True)
        monitor.start()
        try:
            yield proc
        finally:
            done.set()
            monitor.join()
            supervise.stop(proc)


def get(url):
    with urllib.request.urlopen(url, timeout=10) as response:
        return json.load(response)


def driver(text):
    return next((s for s in text.splitlines() if s.startswith("crimson: ") and
                 "(driver " in s), None)


def refusal(url, meta):
    payload = {"model": "amd-engine", "messages": [{"role": "user", "content": "test"}],
               "max_tokens": 1}
    request = urllib.request.Request(url + "/v1/chat/completions", json.dumps(payload).encode(),
                                     {"Content-Type": "application/json"})
    meta["attempts"] = []
    for _ in range(2):
        try:
            with urllib.request.urlopen(request, timeout=90):
                raise RuntimeError("the 1 MiB cap was ignored")
        except urllib.error.HTTPError as error:
            with error:
                body = json.load(error)
            health = get(url + "/health")
            meta["attempts"].append(dict(status=error.code, body=body, health=health))
            if error.code != 503 or "device: need" not in body["error"]["message"]:
                raise RuntimeError("unexpected refusal")
            if (health["status"], health["loaded"], health["pending"]) != ("ok", False, 0):
                raise RuntimeError("unhealthy after refusal")


def text_hashes(rows):
    results = [r for r in rows if r.get("type") == "row"]
    expected = [("reason", 407, 1, 0, 64), ("copy", 1307, 1, 0, 64)]
    if [(r["prompt"], r["prompt_n"], r["seed"], r["cache_n"], r["predicted_n"]) for r in results] != expected:
        raise ValueError("need complete uncached reason and copy outputs")
    if any(not re.fullmatch("[a-f0-9]{16}", r.get("text_hash") or "") for r in results):
        raise ValueError("missing output hash")
    return [r["text_hash"] for r in results]


def token_comparison(out, reference, meta, text_only=False):
    if not text_only:
        rows = [json.loads(line) for line in (out / "tokens.jsonl").read_text().splitlines()]
        if [(r["prompt_n"], r["seed"], len(r["ids"])) for r in rows] != [(407, 1, 64), (1307, 1, 64)]:
            raise ValueError("need complete reason and copy token traces")
    if not reference:
        return
    prev = json.loads((reference / "matrix.jsonl").read_text().splitlines()[0])
    if prev.get("outcome") != "completed" or prev.get("fault") is not False:
        raise ValueError("control was incomplete")
    for key in ["gpu", "pci", "driver", "kernel", "ngram", "ctx", "client_sha256", "workloads"]:
        if prev[key] != meta[key]:
            raise ValueError(f"unmatched control {key}")
    for key in ["kv", "prefill_chunk_tokens", "prefill_format", "seqs", "spec_depth", "kv_hot"]:
        if prev["engine"][key] != meta["engine"][key]:
            raise ValueError(f"unmatched control {key}")
    if text_only:
        equal = meta["text_hashes"] == prev["text_hashes"]
        meta["comparison"] = dict(equal=equal, method="text_hash")
        if not equal:
            raise ValueError("greedy output hashes differ")
        return
    baseline = [json.loads(line) for line in (reference / "tokens.jsonl").read_text().splitlines()]
    for a, b in zip(baseline, rows, strict=True):
        if (a["seed"], a["prompt_n"]) != (b["seed"], b["prompt_n"]):
            raise ValueError("unmatched token trace")
        for i, (x, y) in enumerate(zip(a["ids"], b["ids"], strict=True)):
            if x != y:
                meta["comparison"] = dict(equal=False, prompt_n=b["prompt_n"], index=i, a=x, b=y)
                raise ValueError("first unequal greedy token")
    meta["comparison"] = dict(equal=True, tokens=128)


def variant(a, out, env, d, meta):
    spec = 0 if a.phase in ("plan", "reason", "greedy", "upload", "upload-text", "refuse") else 2
    if a.phase == "plan" and a.plan_spec is not None:
        spec = a.plan_spec
    args = [a.server, "--device", str(a.device), "--ctx", str(a.ctx),
            "--kv", "q8", "--spec", str(spec), "--prefill", "f16"]
    if a.profile == "auto":
        args += ["--auto-host-experts"]
        env["TEST_AUTO_HOST_EXPERTS"] = "1"
    if a.layers is not None:
        args += ["--host-expert-layers", str(a.layers)]
        env["TEST_HOST_EXPERT_LAYERS"] = str(a.layers)
    if a.order:
        args += ["--spill-order", a.order]
        env["TEST_SPILL_ORDER"] = a.order
    if a.cap_mib:
        args += ["--vram-cap-mib", str(a.cap_mib)]
        env["TEST_VRAM_CAP_MIB"] = str(a.cap_mib)
    log = out / "worker.log"
    if a.phase == "plan" or a.phase in device_tests.CASES:
        cmd = args + ["--print-plan"] if a.phase == "plan" else device_tests.command(a, env, meta)
        meta["binary_sha256"] = digest(cmd[0])
        with process(cmd, env, log, d, meta["peaks"]) as proc:
            rc = supervise.wait(proc, proc, log, meta, timeout=3600)
        text = log.read_text()
        if rc:
            raise RuntimeError(f"worker exit {rc}")
        if a.phase == "plan":
            meta["plan"] = json.loads(next(s for s in text.splitlines() if s.startswith("{")))
        else:
            device_tests.validate(a, text, meta)
        return
    url = f"http://127.0.0.1:{a.port}"
    args += ["--host", "127.0.0.1", "--port", str(a.port)]
    if a.phase != "refuse":
        args += ["--preload"]
    if a.phase == "greedy":
        args += ["--round-log", out / "rounds.jsonl"]
        if not a.text_only:
            # Builds from before 2026-12-16 know only the variable.
            usage = subprocess.run([args[0], "--help"], capture_output=True, text=True, check=True)
            if "--test-token-log" in usage.stdout:
                args += ["--test-token-log", out / "tokens.jsonl"]
            else:
                env["AMD_ENGINE_TEST_TOKEN_LOG"] = str(out / "tokens.jsonl")
    with process(args, env, log, d, meta["peaks"]) as proc:
        watchdog = supervise.Watchdog()
        for _ in range(1200):
            watchdog.check(proc, meta, 600)
            text = log.read_text()
            if proc.poll() is not None or "engine: preload:" in text or FAULT.search(text):
                raise RuntimeError("worker failed before measurement")
            if "listening on" in text and (a.phase == "refuse" or "engine: model loaded in " in text):
                break
            time.sleep(.5)
        else:
            raise TimeoutError("no loaded worker")
        if a.phase == "refuse":
            refusal(url, meta)
            return
        engine = get(url + "/v1/models")["data"][0]["meta"]["engine"]
        meta["engine"] = engine
        if engine["ctx"] != a.ctx or engine["kv"] != "q8_0" or engine["spec_depth"] != spec:
            raise RuntimeError("unexpected serving configuration")
        if a.chunk and engine["prefill_chunk_tokens"] != a.chunk:
            raise RuntimeError("chunk changed")
        if engine["seqs"] != 1 or engine["prefill_format"] != "f16":
            raise RuntimeError("unexpected math or sequence count")
        if a.profile != "auto" and engine["host_expert_layers"] != (a.layers or 0):
            raise RuntimeError("manual placement changed")
        if a.profile == "auto" and "placement" not in engine:
            raise RuntimeError("missing active placement")
        counts = {"reason": "407", "greedy": "407,1307", "short": "1307,19505,407",
                  "long80k": "65291", "long128k": "127998", "long250k": "249978"}
        prompts = {"short": "copy,long,reason", "greedy": "reason,copy"}.get(a.phase, a.phase)
        for warm in ([False, True] if a.phase == "short" else [a.phase.startswith("long")]):
            path = out / ("warm.jsonl" if warm else "cold.jsonl")
            cmd = [a.client, "--url", url, "--out", path, "--prompts", prompts,
                   "--expect-prompt-tokens", counts[a.phase],
                   "--seeds", "5" if spec else "1", "--n", "512" if spec else "64"]
            if a.phase == "greedy":
                cmd += ["--temp", "0", "--no-warmup"]
            with path.with_suffix(".log").open("x") as f:
                client = subprocess.Popen(cmd + (["--warm"] if warm else []), env=env,
                                          stdout=f, stderr=subprocess.STDOUT)
                try:
                    rc = supervise.wait(client, proc, log, meta, timeout=7200)
                    if rc:
                        raise RuntimeError(f"client exit {rc}")
                finally:
                    supervise.stop(client)
            rows = list(map(json.loads, path.read_text().splitlines()))
            if rows[0]["system"]["pci"] != meta["pci"]:
                raise RuntimeError("benchmark PCI address differs from selected card")
            meta["workloads"] = rows[0]["run"]["workloads"]
            if rows[-1]["type"] != "end" or any(not w.get("sha256") for w in meta["workloads"]):
                raise RuntimeError("incomplete endpoint trace or workload hash")
            if a.phase == "greedy":
                meta["text_hashes"] = text_hashes(rows)
            if FAULT.search(log.read_text()):
                raise RuntimeError("device fault")
            if proc.poll() is not None:
                raise RuntimeError("worker exited during benchmark")


def main():
    a = arguments()
    out = a.out
    out.mkdir(mode=0o700, parents=True, exist_ok=False)
    d = Path("/sys/class/drm") / a.card / "device"
    env = {k: v for k, v in os.environ.items() if not k.startswith(
        ("AMD_ENGINE_", "TEST_", "KV_", "PF_", "ATTN_", "AMD_SWARM", "AMD_DECISION"))}
    env.update(AMD_ENGINE_DEVICE=str(a.device), AMD_ENGINE_MODEL=str(a.model.resolve()),
               AMD_ENGINE_GPU_REPORT="1", KV_Q8="1", PF_F16="f16")
    if a.chunk:
        env["PF_MAX_TOK"] = str(a.chunk)
    stamp = datetime.now(timezone.utc)
    meta = dict(case=a.case, profile=a.profile, phase=a.phase, time=stamp.isoformat(),
                git=command("git", "rev-parse", "HEAD"), cap_mib=a.cap_mib, ctx=a.ctx,
                kernel=platform.release(), clock=read(d / "power_dpm_force_performance_level"),
                pci_id=read(d / "device"), peaks={}, log=str(out / "worker.log"),
                engine=None, plan=None, comparison=None, dma_bytes=None, misses=None)
    try:
        meta["gpu"], meta["pci"] = check_card(a, env, d)
        env["AMD_ENGINE_BENCH_PCI"] = meta["pci"]
        meta["before"] = idle(d)
        meta["gtt_before"] = read(d / "mem_info_gtt_used")
        meta["server_version"] = command(str(a.server), "--version")
        meta["order"] = a.order
        meta["manual_layers"] = a.layers
        meta["host_ram"] = {k: int(v) * 1024 for k, v in re.findall(
            r"^(MemTotal|MemAvailable):\s+(\d+)", read(Path("/proc/meminfo")) or "", re.M)}
        meta["binary_sha256"] = digest(a.server)
        meta["client_sha256"] = digest(a.client) if a.client.is_file() else None
        data = subprocess.check_output([a.server, "--print-config", "--hash-weights"], env=env)
        table = json.loads(data)["ngram"]
        meta["ngram"] = table
        if (table["primary_sha256"], table["file_sha256"]) != SHARDS or table["format"] != "IQ4_NL":
            raise RuntimeError("unverified stock shards")
        variant(a, out, env, d, meta)
        meta["driver"] = driver(read(out / "worker.log") or "")
        if a.phase == "greedy":
            token_comparison(out, a.reference, meta, a.text_only)
        meta["outcome"] = "completed"
    except BaseException as exc:
        meta.update(outcome="stopped", error=str(exc))
        raise
    finally:
        text = read(out / "worker.log") or ""
        meta["driver"] = driver(text)
        supervise.record_fault(out, stamp, text, meta)
        with (out / "matrix.jsonl").open("x") as f:
            print(json.dumps(meta), file=f)
            for path in (out / "cold.jsonl", out / "warm.jsonl"):
                if not path.exists():
                    continue
                rows = list(map(json.loads, path.read_text().splitlines()))
                for row in rows:
                    if row.get("type") == "row":
                        print(json.dumps(dict(**meta, raw=str(path), measurement=row,
                                              request_workloads=rows[0]["run"]["workloads"])), file=f)
        if meta["fault"]:
            raise SystemExit("Device fault. Stop testing and retain the kernel log.")


if __name__ == "__main__":
    main()
