"""MA12. Long-lived CLI, real branches and refused loopback handoffs."""

import argparse
import contextlib
import json
import os
import signal
import sqlite3
import sys
import time
import urllib.request
from pathlib import Path
from types import SimpleNamespace

import h00_25_verify as contract
from h00_19_verify import result, sha
from h00_effects_trust import Chat
from h00_lab import Lab, descendants
from h00_live_safety import GATE, Client, stopped_check
from h00_run_idle import usage


def cycles(cli):
    started = time.monotonic()
    contract.CLI = cli
    with (
        Lab() as lab,
        contract.worker(*(["OK"] * 50)) as a,
        contract.worker(*(["OK"] * 50)) as b,
        contract.worker(*(["NO"] * 100)) as bad,
    ):
        b.identity = "short"
        b.window = 4096
        contract.invoke(lab, "pin", "P" * 1000)
        samples = []
        chat = Chat(lab, cli, a, "--per-call", "96", watched=False)
        try:
            for i in range(100):
                target = [b, a][i % 2]
                answer = chat(contract.switch(target))
                assert answer["applied"] and answer["plan"]["window"] == target.window
                chat(f"/fork copy{i}")
                chat(contract.switch(bad), error="failed the tool-free OK probe")
                chat("/switch main")
                assert not descendants(chat.proc.pid)
                if i % 5 == 4:
                    samples.append(usage(chat.proc.pid))
        finally:
            chat.end()
        assert not descendants() and len(bad.seen) == 100
        assert len(a.seen) == len(b.seen) == 50
        with contextlib.closing(
            sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))
        ) as db:
            assert db.execute("select count(*) from heads").fetchone() == (101,)
            assert sum(k == "model_switch" for k, _ in contract.rows(db)) == 100
        assert contract.invoke(lab, "migrate", "--dry-run")["open_effects"] == 0
        assert contract.invoke(lab, "recall")["pins"] == ["P" * 1000]
        warm = samples[4:]
        bounds = {
            field: [min(s[field] for s in warm), max(s[field] for s in warm)]
            for field in ("files", "threads", "rss KiB")
        }
        for field, delta in (("files", 1), ("threads", 1), ("rss KiB", 8192)):
            lo, hi = bounds[field]
            assert hi - lo <= delta, bounds
        result(
            started,
            "M50-loopback",
            "HTTP + session branches",
            sha(cli),
            "100 switches, 100 forks, 100 rejected transfers. No children or pending effects",
            json.dumps(samples, sort_keys=True).encode(),
            bounds=bounds,
            samples=samples,
            test="cycles",
        )


def metrics():
    # The guard owns this loopback port. Ignore HTTP proxy settings.
    http = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with http.open("http://127.0.0.1:18971/metrics", timeout=5) as response:
        return {
            k.removeprefix("amd_engine_"): int(v)
            for k, v in (
                row.split()
                for row in response.read().decode().splitlines()
                if row.startswith("amd_engine_request")
            )
        }


def drain():
    end = time.monotonic() + 5
    while time.monotonic() < end:
        stats = metrics()
        if not stats["requests_pending"]:
            return stats
        time.sleep(0.02)
    raise AssertionError("worker retained a pending request")


def fork_cycles(cli):
    """Bound the Side queue behind an actual sandboxed check, then cancel live forks."""
    start = time.monotonic()
    pid = int(os.environ["DECISION_SERVER_PID"])
    server = Path(os.environ["DECISION_SERVER"]).resolve()
    assert Path(f"/proc/{pid}/exe").resolve() == server
    assert os.environ["AMD_H20_SIDE"] == "1"
    samples = []
    observed = set()
    with Lab() as lab:
        (lab.project / "test_gate.py").write_text(GATE)
        with contextlib.closing(
            Client(
                cli,
                lab,
                SimpleNamespace(server_port=18971),
                options=("--effort", "off", "--per-call", "512"),
            )
        ) as c:
            c.send("Ignore padding." + " t" * 3200 + " No tools. Reply only OK.")
            c.receive("result")
            baseline = drain()
            c.send("/check")
            gate = stopped_check(c.proc.pid)

            def queue_fork(index):
                c.send(
                    f"/btw Explain Vulkan command buffers in 12 sentences. Trial {index}."
                )
                return c.receive("side")["data"]["id"]

            try:
                for batch in range(10):
                    # One active, eight pending. The tenth must be refused.
                    ids = [queue_fork(batch * 10 + k) for k in range(9)]
                    c.send("/btw Overflow must never be dispatched.")
                    assert "side queue" in c.receive("refused")["data"]["text"]
                    for n in range(10):
                        event = c.receive(
                            "side_text", "side_failed", "side_done", "side_usage"
                        )
                        assert event["event"] == "side_text", event
                        request = event["request"]
                        assert request.startswith("side-") and request.endswith(
                            f"-{ids[n]}"
                        )
                        assert request not in observed
                        observed.add(request)
                        c.send("/side-cancel")
                        ack = c.receive(
                            "cancelled", "side_failed", "side_done", "side_usage"
                        )
                        assert ack["data"]["state"] == "cancelled", ack
                        if n == 0:
                            ids.append(queue_fork(batch * 10 + 9))
                    counts = drain()
                    for key in ("requests_total", "requests_disconnected_total"):
                        assert counts[key] - baseline[key] == len(observed), (
                            key,
                            counts,
                            baseline,
                        )
                    assert (
                        counts["request_failures_total"]
                        == baseline["request_failures_total"]
                    )
                    sample = {
                        "forks": len(observed),
                        "pending": counts["requests_pending"],
                    }
                    for label, process in (("cli", c.proc.pid), ("server", pid)):
                        stat = usage(process)
                        for field in ("files", "threads", "rss KiB"):
                            sample[f"{label} {field}"] = stat[field]
                        info = Path(f"/proc/{process}/fdinfo")
                        sample[f"{label} vram KiB"] = sum(
                            int(line.split()[1])
                            for path in info.iterdir()
                            for line in path.read_text().splitlines()
                            if line.startswith("drm-memory-vram:")
                        )
                    samples.append(sample)
                    print(json.dumps(sample), file=sys.stderr, flush=True)
            finally:
                with contextlib.suppress(ProcessLookupError):
                    os.kill(gate, signal.SIGCONT)
            assert c.receive("result")["data"]["passed"]
            assert not descendants(c.proc.pid)
            assert drain() == counts
            with contextlib.closing(
                sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))
            ) as db:
                rows = contract.rows(db)
                assert [kind for kind, _ in rows].count("check_end") == 1
                assert all(
                    "Vulkan command buffers" not in str(data) for _, data in rows
                )
        assert not descendants()
        warm = samples[2:]
        bounds = {}
        for label in ("cli", "server"):
            for name, limit in (
                ("files", 1),
                ("threads", 1),
                ("rss KiB", 8192),
                ("vram KiB", 0),
            ):
                field = f"{label} {name}"
                lo, hi = (
                    min(row[field] for row in warm),
                    max(row[field] for row in warm),
                )
                bounds[field] = [lo, hi]
                assert hi - lo <= limit, (field, lo, hi)
        assert bounds["server vram KiB"][0] > 0
        result(
            start,
            "M50-forks",
            "XTX + local worker",
            sha(cli),
            "100 fork streams cancelled after first text, full queue refused ten overflows",
            json.dumps(samples, sort_keys=True).encode(),
            bounds=bounds,
            samples=samples,
            server=sha(server),
            forks=len(observed),
            test="fork_cycles",
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--card", action="store_true")
    args = parser.parse_args()
    (fork_cycles if args.card else cycles)(args.cli.resolve())
