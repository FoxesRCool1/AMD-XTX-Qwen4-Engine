"""Private native restart fixture. Run under tools/decision/xtx.sh native."""

import hashlib
import json
import os
import resource
import shutil
import struct
import subprocess
import sys
import threading
import time
from contextlib import contextmanager
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from restart_report import compare, events, summary


def monitor(p, out):
    gpu = Path("/sys/class/drm/card1/device")
    with (out / "gpu").open("x") as f:
        while p.poll() is None:
            print(
                time.monotonic(),
                *(
                    int((gpu / ("mem_info_" + heap + "_used")).read_text())
                    for heap in ("vram", "gtt")
                ),
                file=f,
                flush=True,
            )
            time.sleep(0.2)


FIRST = "Our project identifier is ORBIT-712. Remember this identifier. Call read_range on lib.rs then reply only with the port number."
QUESTION = (
    "Call read_range exactly once with path proof.txt and no other arguments. "
    "Then reply only with the original project identifier from the first user message, "
    "a space and the value in proof.txt. No markdown."
)
EXPECTED = "ORBIT-712 ZINC-854"


def archive(count):
    # Flatten the source, diff and test output into one chat input line.
    return (
        "Archive the following Rust changes and CI log for later. "
        + "".join(
            f" fn f{i}(x:u32)->u32{{x+{i % 97}}} diff -{i % 97} +{i % 97 + 1} cargo test f{i} ... ok |"
            for i in range(count)
        )
        + " End of archive. Acknowledge receipt with only OK. No tools."
    )


@contextmanager
def base_file(root, state, case):
    if case in {"cold", "seed", "control", "resume"}:
        yield
        return
    src = next((root / "seed" / "history").rglob("native.ckpt"))
    dst = next(state.rglob("history.sqlite")).with_name(src.name)
    prior = src.stat()
    src.rename(dst)
    try:
        yield
    finally:
        current = dst.stat()
        dst.rename(src)
        assert (
            current.st_ino == prior.st_ino and current.st_mtime_ns == prior.st_mtime_ns
        )
        assert current.st_size == prior.st_size


def case_valid(name):
    return name.split("-")[0] in {
        "control",
        "resume",
        "seed",
        "short",
        "large",
        "hit",
        "cold",
        "grow",
        "chain",
        "missing",
        "wrong",
        "corrupt",
        "changed",
    }


if __name__ == "__main__":
    if not __debug__:
        sys.exit("Run this probe with assertions enabled")
    if sys.argv[1] == "compare":
        compare(Path(sys.argv[2]), sys.argv[3:])
        sys.exit()
    os.umask(0o077)
    cli = Path(os.environ["HARNESS_CLI"]).resolve()
    root = Path(sys.argv[1]).resolve()
    mode = sys.argv[2]
    project = root / "project"
    out = root / mode
    out.mkdir(parents=True)
    state = root / "state"
    assert case_valid(mode), mode
    before = 0
    case = mode.split("-")[0]
    small = case in {"control", "resume"}
    capacity = 131072 if small else 524288
    minimum = 500000
    if case in {"control", "seed"}:
        project.mkdir()
        (project / "lib.rs").write_text("pub const PORT: u16 = 4713;\n")
    if case == "control":
        # Use the original build's CLI and automatic publication policy.
        (project / "aux.rs").write_text("pub const PORT: u16 = 8543;\n")
        lines = [
            "The project code is 712. Use read_range on lib.rs and report PORT.",
            "Review test log data. "
            + "".join(
                f" fn f{n % 900}(x:u32)->u32{{x+1}} // diff -0 +1 tests OK"
                for n in range(1300)
            )
            + " End log. Reply only OK.",
        ]
    elif case == "resume":
        before = events(state)[-1][0]
        lines = [
            "Read aux.rs with read_range and reply only with project code and PORT."
        ]
    elif case == "seed":
        (project / "proof.txt").write_text("ZINC-854\n")
        (project / "ci.txt").write_text(
            "".join(f"test case_{i} ok\n" for i in range(200))
        )
        lines = [FIRST, archive(13519)]
    else:
        source = root / (sys.argv[3] if len(sys.argv) > 3 else "seed") / "history"
        shutil.copytree(source, state, ignore=shutil.ignore_patterns("native.ckpt*"))
        before = events(state)[-1][0]
        db = next(state.rglob("history.sqlite"))
        if case in {"chain", "missing", "corrupt", "wrong"}:
            for i in [1, 2]:
                if i == 2 and case == "missing":
                    continue
                target = db.with_name(f"native.ckpt.{i}")
                old = 1 if i == 2 and case == "wrong" else i
                shutil.copyfile(next(source.rglob(f"native.ckpt.{old}")), target)
                if i == 2 and case == "corrupt":
                    with target.open("r+b") as f:
                        f.seek(-33, os.SEEK_END)
                        x = f.read(1)[0]
                        f.seek(-1, os.SEEK_CUR)
                        f.write(bytes([x ^ 1]))
        lines = [QUESTION]
        if case in {"short", "grow"}:
            lines = [
                f"Call read_range on ci.txt with start={i} and end={i}. Reply only with the test name."
                for i in range(1, 7 if case == "grow" else 5)
            ]
        if case in {"large", "grow"}:
            if case == "large":
                lines = []
            lines.append(
                "Read all of ci.txt (lines 1 through 200) with read_range and report only the last case name."
            )
        if case == "changed":
            # Changes the system instruction before any user tokens.
            os.environ["AMD_H20_PIN_GUIDE"] = "1"
    cmd = [
        cli,
        "agent",
        "chat",
        "--workspace",
        project,
        "--backend",
        "native",
        "--seqs",
        "1",
        "--checkpoint",
        "--json",
        "--spec",
        "2",
        "--effort",
        "off",
        "--per-call",
        "128",
        "--kv",
        "q8",
        "--ctx",
        str(capacity),
        *([] if small else ["--experimental-context"]),
        "--stable-tool-results",
        "--mode",
        "read-only",
    ]
    if not small:
        cmd.extend(
            [
                "--reference",
                "--round-log",
                out / "rounds",
                "--test-token-log",
                out / "tokens",
            ]
        )
    if case == "seed":
        cmd.extend(["--checkpoint-min", str(minimum)])
    elif case == "grow":
        cmd.extend(["--checkpoint-replay-ms", "635"])
    elif not small:
        cmd.append("--checkpoint-read-only")
    with (
        base_file(root, state, case),
        (out / "log").open("x") as err,
        (out / "out").open("x") as stdout,
    ):
        start = time.monotonic()
        p = subprocess.Popen(
            cmd,
            stdin=subprocess.PIPE,
            stdout=stdout,
            stderr=err,
            text=True,
            env=dict(os.environ, AMD_AGENT_HOME=str(root / "state")),
        )
        print(mode, p.pid, flush=True)
        threading.Thread(target=monitor, args=(p, out), daemon=True).start()
        p.communicate(
            "\n".join(
                [
                    "/engine temperature=0",
                    "/engine",
                    *lines,
                    "/context",
                    "/quit",
                    "",
                ]
            )
        )
        (out / "run").write_text(
            json.dumps(
                {
                    "pid": p.pid,
                    "status": p.returncode,
                    "rss_kib": resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss,
                    "ms": 1000 * (time.monotonic() - start),
                }
            )
        )
    assert p.returncode == 0
    history = state if small else out / "history"
    if not small:
        state.rename(history)
    row = summary(history, out, before, capacity)
    checks = [c["checkpoint"] for c in row["calls"]]
    if case == "control":
        assert 30000 <= row["calls"][-1]["fresh"] < 40000
        assert checks[-1]["save"] == "saved" and checks[-1]["written_bytes"] < 2**32
    elif case == "resume":
        print(row["calls"][0])
        assert len(checks) == 2 and len(row["tools"]) == 1
        assert row["tools"][0][0] == "read_range"
        assert row["results"][0]["path"] == "aux.rs"
        assert all(value in row["answers"][0] for value in ("712", "8543"))
        control = json.loads((root / "control" / "summary").read_text())
        assert row["run"]["pid"] != control["run"]["pid"]
        expected = (
            "hit"
            if "saved_prefix" in control["calls"][-1]["checkpoint"]
            else "missing_prefill_plan"
        )
        assert checks[0]["load"] == expected
        assert row["calls"][0]["cache"] == checks[0].get("tokens", 0)
    elif case == "seed":
        assert row["tools"] and row["calls"][-1]["n"] >= minimum
        assert not any(
            "ZINC-854" in str(d)
            for _, k, d in events(out / "history")
            if k in {"user", "tool_end"}
        )
        path = next((out / "history").rglob("native.ckpt"))
        with path.open("rb") as f:
            magic, key, n, count = struct.unpack("<8s32sII", f.read(48))
            assert (
                magic == b"AMDKV002" and n == checks[-1]["saved_prefix"] and count > 0
            )
            f.seek(0)
            digest = hashlib.file_digest(f, "sha256").hexdigest()
        (out / "identity").write_text(
            json.dumps(
                {
                    "prefix": n,
                    "batches": count,
                    "sha256": digest,
                    "build_model": key.hex(),
                }
            )
        )
        assert sum(c.get("save") == "saved" for c in checks) == 1
        assert checks[-1]["saved_prefix"] >= minimum
        assert (
            next((out / "history").rglob("native.ckpt")).stat().st_size
            == checks[-1]["written_bytes"]
        )
    else:
        first = row["calls"][0]
        print(first)
        expect = {"cold": "missing", "changed": "prefix_miss"}.get(case, "hit")
        assert checks[0]["load"] == expect
        assert first["cache"] == checks[0].get("tokens", 0)
        if case in {"hit", "short", "large", "grow"}:
            identity = json.loads((root / "seed" / "identity").read_text())
            assert first["cache"] == identity["prefix"] >= minimum
        if case == "grow":
            assert len(row["tools"]) == 7
            assert all(c["save"] in {"deferred", "delta"} for c in checks)
            assert [c["saved_generation"] for c in checks if c["save"] == "delta"] == [
                1,
                2,
            ]
            assert checks[-1]["save"] == "delta"
            for c in checks:
                assert (c["save"] == "delta") == (
                    c["estimated_ms"] >= c["threshold_ms"]
                )
        else:
            assert all(c["save"] == "read_only" for c in checks)
        if case == "chain":
            parent = json.loads((source.parent / "summary").read_text())
            assert checks[0]["generation"] == 2
            assert first["cache"] == parent["calls"][-1]["checkpoint"]["saved_prefix"]
        if case in {"missing", "corrupt", "wrong"}:
            assert checks[0]["generation"] == 1
            assert (
                checks[0]["chain_stop"]
                == {
                    "missing": "missing",
                    "wrong": "incompatible",
                    "corrupt": "invalid_payload",
                }[case]
            )
        if case == "short":
            assert len(row["tools"]) == 4 and len(row["results"]) == 4
        if case == "large":
            assert (
                row["results"][0]["path"] == "ci.txt"
                and len(row["results"][0]["preview"]) > 3000
            )
        if case in {"hit", "cold", "chain", "corrupt", "missing", "wrong"}:
            assert row["answers"] == [EXPECTED]
            assert len(checks) == 2 and len(row["tools"]) == 1
            dispatch = [
                (k, d)
                for _, k, d in events(out / "history", before)
                if k in {"tool_start", "tool_end", "reply", "tool_reuse"}
            ]
            assert [k for k, d in dispatch] == [
                "reply",
                "tool_start",
                "tool_end",
                "reply",
            ]
            assert dispatch[1][1]["call_id"] == dispatch[2][1]["call_id"]
            assert (
                dispatch[0][1]["finish"] == "tool_calls"
                and dispatch[-1][1]["finish"] == "stop"
            )
            assert checks[1]["load"] == "in_memory"
            assert not row["results"][0].get("truncated")
            assert row["results"][0]["path"] == "proof.txt"
            assert row["tools"][0] == (
                "read_range",
                hashlib.sha256(b'{"path":"proof.txt"}').hexdigest(),
            )
            assert row["results"][0]["preview"] == "1: ZINC-854"
            assert (
                row["results"][0]["version"]
                == hashlib.sha256((project / "proof.txt").read_bytes()).hexdigest()
            )
