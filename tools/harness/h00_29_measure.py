"""Step 29. One worker, four CLI paths, fresh stores, matched warm prefixes."""

import hashlib
import itertools
import json
import os
import platform
import resource
import sqlite3
import subprocess
import sys
import time
from contextlib import closing
from pathlib import Path

import h19
import h19_report
from h00_lab import Lab
from session_state import read_object

ROOT = Path("target/step29").absolute()
GPU = Path("/sys/class/drm/card1/device")
ARMS = {"A": "before", "B": "timed", "C": "after"}
CLIS = {k: ROOT / f"{v}-cli" for k, v in ARMS.items()}
BUILDS = {
    "A": "05b2ee16ac3406999f1a7caa478e3ebc3465c631d9688e861122580f48ca35c3",
    "B": "f655ffef8197442a49ab353e98d59cb75d2bd1ee25b0bf1f41b89197125c15f2",
    "C": "bd6d1fe87bb6e7d53b84241b215f6d02f30800c57c98bf59716572dfe434f344",
    "server": "0f088ad21111102c60428d80ecd6a4062391b7109fe7988f9368a11d8994788c",
}
SIZES = (4096, 32768, 131072)
PATHS = ("A", "B", "legacy", "C")


def verify():
    for key, path in {**CLIS, "server": ROOT / "server"}.items():
        if h19.digest(path) != BUILDS[key]:
            raise ValueError(f"unverified {key}")


def emit(**row):
    print(json.dumps(row, allow_nan=False), flush=True)


def gpu():
    temp = next((GPU / "hwmon").glob("*/temp1_input"))
    memory = Path(f"/proc/{os.environ['DECISION_SERVER_PID']}/smaps_rollup").read_text()
    return dict(
        clock=(GPU / "power_dpm_force_performance_level").read_text().strip(),
        temperature_c=int(temp.read_text()) / 1000,
        load1=os.getloadavg()[0],
        kernel=platform.release(),
        server_pss_kib=int(memory.split("\nPss:")[1].split()[0]),
        **{
            k: int((GPU / k).read_text())
            for k in ("gpu_busy_percent", "mem_info_vram_used", "mem_info_gtt_used")
        },
    )


def events(lab):
    (path,) = lab.sessions.rglob("history.sqlite")
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        return [
            (kind, json.loads(data))
            for kind, data in db.execute("select kind,data from events order by seq")
        ]


def run(arm, prompt, seed):
    cli = CLIS.get(arm, CLIS["C"])
    opt = ["--render", "legacy"] if arm == "legacy" else []
    cmd = [
        cli,
        "agent",
        "chat",
        "--json",
        "--port",
        "18971",
        "--reference",
        "--effort",
        "off",
        "--seed",
        str(seed),
        "--per-call",
        "256",
        *opt,
    ]
    with Lab() as lab:
        before = resource.getrusage(resource.RUSAGE_CHILDREN)
        start = time.monotonic_ns()
        p = subprocess.run(
            cmd,
            cwd=lab.project,
            check=False,
            env=lab.env,
            text=True,
            capture_output=True,
            input=prompt + "\n/quit\n",
            timeout=300,
        )
        wall = (time.monotonic_ns() - start) / 1e6
        after = resource.getrusage(resource.RUSAGE_CHILDREN)
        if p.returncode or not p.stdout:
            raise RuntimeError(p.stderr[-300:])
        reply = json.loads(p.stdout.splitlines()[0])
        if "error" in reply:
            raise RuntimeError(reply["error"][:300])
        rows = events(lab)
        (req,) = [v for k, v in rows if k == "request"]
        (res,) = [v for k, v in rows if k == "reply"]
        t = res["timings"]
        return dict(
            wall_ms=wall,
            prompt=req["prompt"],
            result=hashlib.sha256(reply["data"]["answer"].encode()).hexdigest(),
            tokens=res["usage"]["prompt_tokens"],
            finish=res["finish"],
            cpu_ms=1000
            * ((after.ru_utime - before.ru_utime) + (after.ru_stime - before.ru_stime)),
            read_blocks=after.ru_inblock - before.ru_inblock,
            write_blocks=after.ru_oublock - before.ru_oublock,
            **{
                k: t[k]
                for k in (
                    "cache_n",
                    "prompt_n",
                    "predicted_n",
                    "prompt_ms",
                    "predicted_ms",
                    "draft_n",
                    "draft_n_accepted",
                )
            },
        )


def pattern(n):
    return (
        "Ignore this padding."
        + " t" * n
        + " End of padding. No tools. Copy only this line verbatim: red blue green black white silver gold purple orange yellow pink violet copper gray indigo"
    )


def order(index):
    orders = list(itertools.permutations(PATHS))
    # Reverse each quartet for the adjacent pair. Rotate the first position.
    base = orders[((index // 2) * 7) % len(orders)]
    return base[::-1] if index % 2 else base


def hot():
    verify()
    if (
        Path(os.environ["H15_SERVER"]) != ROOT / "server"
        or os.environ["DECISION_SERVER"] != "tools/tool-routing/park0.sh"
    ):
        raise RuntimeError("expected guarded worker")
    h19.warmup(ROOT / "warmup.json")
    offset = run("C", pattern(12), 11)["tokens"] - 12
    for size in SIZES:
        prompt = pattern(size - offset)
        for i in range(-6, 30):
            seed = 1 + i % 5
            for pos, arm in enumerate(order(i)):
                if i == -6:
                    h19.warmup(ROOT / "warmup.json")
                row = run(arm, prompt, seed)
                info = gpu()
                ok = (
                    info["clock"] == "high"
                    and row["tokens"] == size
                    and row["finish"] == "stop"
                    and row["cache_n"] == (0 if i == -6 else size - 1)
                    and row["predicted_n"] > 0
                )
                emit(
                    case="cold" if i == -6 else "warm",
                    index=i,
                    position=pos,
                    arm=arm,
                    size=size,
                    seed=seed,
                    build=BUILDS.get(arm, BUILDS["C"]),
                    profile="35B",
                    status="PASS" if ok else "FAIL",
                    reason="" if ok else "clock, length, cache or finish",
                    **row,
                    **info,
                )
                if i < 0 and (row["tokens"] != size or (i > -6 and not row["cache_n"])):
                    raise RuntimeError("invalid calibration or cold warmup")


def matrix():
    verify()
    dest = ROOT / "live"
    manifest = json.loads((dest / "build.json").read_text())
    for name, value in manifest.items():
        path = Path(h19.__file__) if name == "h19.py" else ROOT / name
        if h19.digest(path) != value:
            raise ValueError("build changed")
    reference = None
    for sweep in range(3):
        guard = dest / f"guard-{sweep}"
        if (guard / "diagnostic.log").read_bytes() or (
            guard / "build"
        ).read_text().split()[0] != BUILDS["server"]:
            raise ValueError("bad guard")
        engine = json.loads((guard / "models").read_text())["data"][0]["meta"]["engine"]
        settings = {
            k: engine[k]
            for k in (
                "seq_ctx",
                "kv_hot",
                "seqs",
                "prefill_chunk_tokens",
                "kv",
                "spec_depth",
                "sampling",
                "margins",
                "ngram",
                "profile",
                "mtp_block",
            )
        }
        if list(settings.values())[:6] != [131072, 65536, 1, 1024, "q8_0", 2]:
            raise ValueError("wrong engine settings")
        if sweep and settings != reference:
            raise ValueError("configuration changed")
        reference = settings
        for depth, files, name in h19.schedule(list(ARMS.values()), sweep):
            arm = next(k for k, v in ARMS.items() if v == name)
            tag = f"{depth}-{files}-{name}"
            cell = h19_report.cell(dest, depth, files, name)
            (path,) = (dest / tag).glob("state/**/history.sqlite")
            with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
                uses = [
                    json.loads(r[0])["usage"]
                    for r in db.execute(
                        "select data from events where kind='reply' order by seq"
                    )
                ]
                setup = json.loads(
                    (dest / tag / "turns.jsonl").read_text().splitlines()[0]
                )
                end = setup["commit"]
                journal = 0
                if arm == "C":
                    journal = db.execute(
                        "select sum(length(cast(body as blob))+length(digest)) from journal where seq>?",
                        (end,),
                    ).fetchone()[0]
                binding = 0
                roots = set()
                for seq, key in db.execute("select seq,state from events order by seq"):
                    if seq > end and key not in roots:
                        obj = read_object(path, db, key)
                        if "binding" in obj:
                            binding += len(h19_report.compact(obj))
                            del obj["binding"]
                            binding -= len(h19_report.compact(obj))
                    roots.add(key)
            failures = h19_report.compare(cell, cell, depth)
            if cell["setup_cached"] != 0:
                failures.append("warm setup")
            emit(
                case=tag,
                arm=arm,
                size=depth,
                seed=11,
                sweep=sweep,
                profile="35B",
                build=BUILDS[arm],
                status="FAIL" if failures else "PASS",
                reason=failures,
                settings=settings,
                journal_bytes=journal,
                binding_bytes=binding,
                setup_ms=setup["wall_ms"],
                actual=[
                    [u["prompt_tokens"], u["prompt_tokens_details"]["cached_tokens"]]
                    for u in uses
                ],
                **cell,
            )


if __name__ == "__main__":
    {"hot": hot, "h19": matrix, "verify": verify}[sys.argv[1]]()
