"""T13, T14, T17 and T22 of todo/2026-12-16-h00.md with the real model. The card has to be free.

Context 65,536 with the Q8 cache, so that a desktop on the same card keeps its memory. Memory comes from /proc
and from the counters of the driver. They include the desktop, so a comparison allows 300 MiB."""

import contextlib
import http.client
import json
import os
import pathlib
import re
import signal
import subprocess
import threading
import time

import h00_card
from h00_checks import Open, check
from h00_effects_card import ready
from h00_lab import Lab
from h00_run_idle import usage
from h00_run_stop import until

PORT = 18094
ASK = {"messages": [{"role": "user", "content": "Count from 1 to 12, digits only."}]}
ASK |= {"max_tokens": 48, "temperature": 0, "chat_template_kwargs": {}}
ASK |= {"reasoning_effort": "none"}
LONG = ASK | {"max_tokens": 4000, "stream": True}
LONG |= {"messages": [{"role": "user", "content": "Write a very long story."}]}
ROOM = 300


def vram():
    return h00_card.card("mem_info_vram_used") >> 20


class Server:
    def __init__(self, lab, srv, model, port=PORT, log=None, options=(), before=(), ctx=65536):
        self.port, self.log = port, lab.root / f"server-{port}.log"
        command = [*before, srv, "--port", port, "--ctx", ctx, "--kv", "q8"]
        command += options
        env = lab.env | {"AMD_ENGINE_MODEL": str(model)}
        with contextlib.ExitStack() as stack:
            out = log or stack.enter_context(self.log.open("wb"))
            self.proc = subprocess.Popen(
                [str(c) for c in command],
                env=env,
                cwd=lab.root,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=out,
            )

    def __enter__(self):
        if not until(self.listening, 30):
            raise AssertionError(f"not listening, exit {self.proc.poll()}")
        return self

    def __exit__(self, *_):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(30)
            finally:
                self.proc.kill()
                self.proc.wait()

    def listening(self):
        assert self.proc.poll() is None, f"the server ended with {self.proc.poll()}"
        with contextlib.suppress(OSError):
            return self.call("/health")[0] == 200
        return False

    def open(self, path, body=None, timeout=120):
        link = http.client.HTTPConnection("127.0.0.1", self.port, timeout=timeout)
        data = None if body is None else json.dumps(body)
        kind = {"Content-Type": "application/json"}
        link.request("GET" if body is None else "POST", path, data, kind)
        return link

    def call(self, path, body=None, timeout=120):
        with contextlib.closing(self.open(path, body, timeout)) as link:
            reply = link.getresponse()
            return reply.status, json.loads(reply.read()), dict(reply.getheaders())

    def health(self):
        return self.call("/health")[1]

    def answer(self):
        status, told, _ = self.call("/v1/chat/completions", ASK)
        assert status == 200, told
        return told["choices"][0]["message"]["content"]

    def stream(self, events=5):
        """An answer that has begun. Closing the link is what a client does that goes away."""
        link = self.open("/v1/chat/completions", LONG)
        reply = link.getresponse()
        assert reply.status == 200, reply.read()
        for _ in range(events * 2):
            assert reply.readline()
        return link, reply

    def memory(self, state):
        text = pathlib.Path(f"/proc/{self.proc.pid}/smaps_rollup").read_text()
        kib = dict(re.findall(r"^(\w+):\s+(\d+) kB", text, re.MULTILINE))
        row = {"state": state, "card MiB": vram()}
        row["card host memory MiB"] = h00_card.card("mem_info_gtt_used") >> 20
        row |= {
            f"{k} MiB": int(kib.get(k, 0)) >> 10
            for k in ("Rss", "Anonymous", "Pss_File", "Pss_Shmem", "Locked")
        }
        found = usage(self.proc.pid)
        return row | {k: found[k] for k in ("files", "threads", "own cpu s")}


@contextlib.contextmanager
def started(srv, model, **options):
    ready(model)
    began, before = time.time(), vram()
    with Lab() as lab:
        with Server(lab, srv, model, **options) as server:
            yield server
        assert until(lambda before=before: vram() < before + ROOM, 10), (before, vram())
    assert not (bad := h00_card.kernel(began)), bad


def freed(server, before, seconds=10):
    assert until(lambda: vram() < before + ROOM, seconds), (before, vram())
    assert not server.health()["loaded"]


def queue(srv, model):
    with (
        check("T17 nine requests at once, and a release that waits") as row,
        started(srv, model) as s,
    ):
        s.answer()
        links = [s.stream()]
        links += [(s.open("/v1/chat/completions", LONG), None) for _ in range(7)]
        assert until(lambda: s.health()["pending"] == 8), s.health()
        status, told, headers = s.call("/v1/chat/completions", ASK)
        row["ninth"] = [status, told["error"]["message"], headers.get("retry-after")]
        assert row["ninth"] == [503, "request queue full", "1"], row
        assert s.health()["status"] == "ok"
        # A client that asks for a release and leaves must not release anything later.
        link = s.open("/unload", {})
        time.sleep(0.5)
        link.close()
        for link, reply in links:
            if reply:
                reply.close()
            link.close()
        assert until(lambda: not s.health()["pending"], 20), s.health()
        time.sleep(1)
        row["still loaded"] = s.health()["loaded"]
        assert row["still loaded"], "an abandoned release was carried out"
        assert s.call("/unload", {})[0] == 200 and not s.health()["loaded"]


def refusal(row, lab, cli, second, pid, name, action):
    command = [
        cli,
        "agent",
        "run",
        "--session",
        "refused",
        "--port",
        str(second.port),
        "Hi",
    ]
    done = subprocess.run(
        command,
        env=lab.env,
        cwd=lab.project,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    row["client"] = done.stderr.strip().splitlines()[-1]
    assert done.returncode == 2 and "cannot load" in row["client"]
    found = re.search(
        rf"^{name} PID {pid} · (\d+) MiB .* · (.*)$", done.stderr, re.MULTILINE
    )
    assert found and action in found[2], "missing owner, size or release method"
    row["owner"] = name
    row["pid matched"] = True
    row["owner MiB"] = int(found[1])
    row["release"] = found[2]
    assert 18000 < row["owner MiB"] < 24576
    health = second.health()
    assert health == {
        "status": "ok",
        "loaded": False,
        "pending": 0,
        "load_refused": True,
    }


def occupied(srv, cli, model):
    with (
        check("T17 another server holds the card") as row,
        started(srv, model) as first,
        Lab() as lab,
        Server(lab, srv, model, PORT + 1) as second,
    ):
        answer = first.answer()
        begun = time.monotonic()
        status, told, _ = second.call("/v1/chat/completions", ASK)
        row["refused after s"] = round(time.monotonic() - begun, 2)
        row["refusal"] = [status, told["error"]["message"]]
        assert status == 503 and "cannot load" in row["refusal"][1], row
        refusal(
            row, lab, cli, second, first.proc.pid, "crimson-server", "POST /unload"
        )
        # Nobody touched the first one, and the card is free for the other as soon as it lets go.
        assert first.health()["loaded"] and first.answer() == answer
        assert first.call("/unload", {})[0] == 200
        assert second.answer() == answer
        assert second.health()["loaded"] and "load_refused" not in second.health()


def endings(srv, model):
    for how in ("SIGTERM", "SIGINT", "SIGHUP", "SIGKILL"):
        with check(f"T14 server, {how} during an answer") as row, Lab() as lab:
            ready(model)
            began, before = time.time(), vram()
            with Server(lab, srv, model) as s:
                _, reply = s.stream()
                row["card MiB"] = [before, vram()]
                begun = time.monotonic()
                s.proc.send_signal(getattr(signal, how))
                row["exit"] = s.proc.wait(20)
                row["ended after s"] = round(time.monotonic() - begun, 2)
                with contextlib.suppress(OSError, http.client.HTTPException):
                    reply.read()
            assert until(lambda before=before: vram() < before + ROOM, 10), (
                before,
                vram(),
            )
            row["card free after s"] = round(time.monotonic() - begun, 2)
            row["card MiB"].append(vram())
            assert not (bad := h00_card.kernel(began)), bad
            assert row["exit"] == (
                0 if how in ("SIGTERM", "SIGINT") else -getattr(signal, how)
            )


def native(cli, model):
    for how in ("SIGTERM", "SIGINT"):
        with check(f"T14 native client, {how} during an answer") as row, Lab() as lab:
            if not cli:
                raise Open("no native build given")
            ready(model)
            began, before = time.time(), vram()
            command = [cli, "agent", "chat", "--events", "--backend", "native"]
            command += ["--ctx", 65536, "--kv", "q8", "--workspace", lab.project]
            proc = subprocess.Popen(
                [str(c) for c in command],
                env=lab.env | {"AMD_ENGINE_MODEL": str(model)},
                cwd=lab.project,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
            threading.Thread(target=proc.stderr.read, daemon=True).start()
            # Ends a test that waits for a line that never comes.
            guard = threading.Timer(90, proc.kill)
            guard.start()
            proc.stdin.write("Write a very long story.\n")
            proc.stdin.flush()
            for line in proc.stdout:
                if json.loads(line)["event"] == "text":
                    break
            row["card MiB"] = [before, vram()]
            begun = time.monotonic()
            proc.send_signal(getattr(signal, how))
            if how == "SIGINT":
                # Ctrl+C ends the turn only, the end of the input ends the client.
                for line in proc.stdout:
                    if (told := json.loads(line))["event"] == "error":
                        break
                assert "cancelled" in told["error"], told
                proc.stdin.close()
            row["exit"] = proc.wait(30)
            guard.cancel()
            row["ended after s"] = round(time.monotonic() - begun, 2)
            assert until(lambda before=before: vram() < before + ROOM, 10), (
                before,
                vram(),
            )
            row["card MiB"].append(vram())
            assert not (bad := h00_card.kernel(began)), bad
            assert row["exit"] == (0 if how == "SIGINT" else -signal.SIGTERM)


def logs(srv, model):
    for name in ("full", "closed"):
        with check(f"T13 the log of the server is {name}: it keeps working") as row:
            if name == "full":
                target = os.open("/dev/full", os.O_WRONLY)
            else:
                reading, target = os.pipe()
                os.close(reading)
            try:
                with started(srv, model, log=target) as s:
                    row["answer"] = s.answer()
                    assert s.call("/unload", {})[0] == 200
                    assert s.answer() == row["answer"]
            finally:
                os.close(target)
    with (
        check("T13 the round log: size per round, and a full disk behind it") as row,
        Lab() as place,
    ):
        path = place.root / "rounds.jsonl"
        with started(srv, model, options=["--round-log", path]) as s:
            answer = s.answer()
            s.answer()
            lines = path.read_text().splitlines()
            row["bytes per round"] = round(path.stat().st_size / len(lines))
            row["rounds of one answer"] = len(lines) // 2
            row["fields"] = sorted(json.loads(lines[0]))
        small = place.root / "small"
        small.mkdir()
        # A file system of one page, seen by the server only. `exec` keeps the process number.
        line = 'mount -t tmpfs -o size=4096 none "$0" && exec "$@"'
        before = ["/usr/bin/unshare", "-rm", "/bin/sh", "-c", line, small]
        options = ["--round-log", small / "rounds.jsonl"]
        with started(srv, model, options=options, before=before) as s:
            for _ in range(4):
                assert s.answer() == answer
            told = [x for x in s.log.read_text().splitlines() if "round log" in x]
            row["told"], row["times"] = told[0], len(told)
            assert "No space left" in told[0] and len(told) <= 4, told


def run(cli, srv, native_cli, model):
    logs(srv, model)
    queue(srv, model)
    occupied(srv, cli, model)
    endings(srv, model)
    native(native_cli, model)
