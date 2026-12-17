"""T02 to T04 and T08 of todo/2026-12-16-h00.md with the real model. The card has to be free.

Small contexts, so that a desktop on the same card keeps its memory. Every start is observed from the first
call to the exit, children included, and runs in a network namespace that has loopback only."""

import json
import pathlib
import subprocess
import time
import urllib.request

import h00_card
from h00_checks import Open, check
from h00_control_cli import wait_for
from h00_effects_data import holders, mark
from h00_lab import Lab, devices, manifest, net, read, starts

# Documented in docs/setup.md.
SHA = {
    "Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf": "9ac1d6d207656af457571f7acd06896f0af1a71c40cd14ea1c99d2c1d2bd1832",
    "Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf": "419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4",
}
PORT = 18091
# Starts the server inside the namespace, waits for it, runs the client and ends the server with SIGTERM.
BOTH = """
ip link set lo up || exit 90
"$1" $2 --offline --port {port} >"$3" 2>&1 &
server=$!
for i in $(seq 300); do
    curl -sf http://127.0.0.1:{port}/health >/dev/null && break
    kill -0 $server 2>/dev/null || exit 91
    sleep 0.1
done
shift 3
"$@"
code=$?
kill -TERM $server
wait $server || exit 92
exit $code
""".replace("{port}", str(PORT))


def ready(model):
    if not model.exists():
        raise Open(f"no model at {model}")
    if subprocess.run(
        ["pgrep", "llama-server|amd-engine-serv|crimson-server"], check=False, capture_output=True
    ).stdout:
        raise Open("another engine is running")
    if h00_card.card("mem_info_vram_used") > 3 << 30:
        raise Open("the card is in use")


def judge(row, lab, events, model, before, began):
    """The same conditions for every start."""
    assert not (found := net(events, "external", "name")), found[:3]
    assert not lab.outside(events), lab.outside(events)[:3]
    weights = [e for e in events if any(".gguf" in p for p in e.get("paths", ()))]
    assert weights and all(e["access"] == "read" for e in weights), weights[:3]
    assert any(d.startswith("/dev/dri/") for d in devices(events)), devices(events)
    assert manifest(model.parent, 0) == before
    assert not (bad := h00_card.kernel(began)), bad
    listens = [
        e
        for e in events
        if e.get("call") == "bind" and e["scope"] not in ("unix", "netlink")
    ]
    assert all(e["scope"] == "loopback" for e in listens), listens
    row["listens"] = sorted({e["to"] for e in listens})
    row["opened"] = sorted({pathlib.Path(p).name for e in weights for p in e["paths"]})
    row["loopback"] = len(net(events, "loopback"))
    row["unix sockets"] = sorted({e["to"] for e in net(events, "unix")})
    row["programs"] = sorted({pathlib.Path(e["paths"][0]).name for e in starts(events)})


def starting(cli, srv, native, model):
    projector = model.with_name("Qwen4-35B-A3B-mmproj-BF16.gguf")
    ask = ["agent", "run", "--non-stream", "--json", "--effort", "off"]
    cases = [
        ("context 32768", "--ctx 32768"),
        ("context 65536, Q8, no MTP", "--ctx 65536 --kv q8 --spec 0"),
        ("context 32768, vision", f"--ctx 32768 --mmproj {projector}"),
        ("context 32768 again", "--ctx 32768"),
    ]
    answers = {}
    for name, options in cases:
        with check(f"T02 T04 server and client offline, {name}") as row, Lab() as lab:
            ready(model)
            lab.env["AMD_ENGINE_MODEL"] = str(model)
            (lab.project / "app.py").write_text("answer = 42\n")
            before, began = manifest(model.parent, 0), time.time()
            client = [cli, *ask, "--workspace", lab.project, "--port", PORT]
            client += ["Reply with the single word ready."]
            command = [
                "/usr/bin/unshare",
                "-rn",
                "/bin/sh",
                "-c",
                BOTH,
                "sh",
                srv,
                options,
            ]
            command += [lab.root / "server.log", *client]
            done, events = lab.run([str(c) for c in command], timeout=180)
            log = (lab.root / "server.log").read_text()
            assert done.returncode == 0, (done.returncode, done.stderr, log[-800:])
            answers[name] = row["answer"] = json.loads(done.stdout)["data"]["answer"]
            assert "ready" in row["answer"].lower()
            judge(row, lab, events, model, before, began)
    with check("T02 the same answer before and after the other settings") as row:
        assert len(answers) == len(cases), "a start is missing"
        row["answers"] = answers
        assert answers[cases[0][0]] == answers[cases[-1][0]]
    with (
        check("T04 native client offline, with a sandboxed check") as row,
        Lab() as lab,
    ):
        if not native:
            raise Open("no native build given")
        ready(model)
        lab.env["AMD_ENGINE_MODEL"] = str(model)
        (lab.project / "test_app.py").write_text(
            "import unittest\nclass T(unittest.TestCase):\n    def test(self): pass\n"
        )
        before, began = manifest(model.parent, 0), time.time()
        client = [
            native,
            *ask,
            "--workspace",
            lab.project,
            "--backend",
            "native",
            "--ctx",
            32768,
        ]
        client += ["--check", "python", "Call run_check once, then say ready."]
        line = 'ip link set lo up && exec "$@"'
        command = ["/usr/bin/unshare", "-rn", "/bin/sh", "-c", line, "sh", *client]
        done, events = lab.run([str(c) for c in command], timeout=240)
        assert done.returncode == 0, done.stderr[-800:]
        told = json.loads(done.stdout)["data"]
        row["answer"], row["verdict"] = told["answer"], told["status"]["result"]
        judge(row, lab, events, model, before, began)
        inside = [e for e in starts(events) if e.get("sandbox")]
        assert any("unittest" in e["argv"] for e in inside), row["programs"]
        # The native worker is called in the process. It needs no socket at all.
        assert not net(events, "loopback"), net(events, "loopback")[:3]


def metadata(srv, model):
    with (
        check("T03 server metadata loads no model and starts no inference") as row,
        Lab() as lab,
    ):
        ready(model)
        lab.env["AMD_ENGINE_MODEL"] = str(model)
        before, began = manifest(model.parent, 0), time.time()
        with (lab.root / "server.log").open("w") as out:
            command = [str(srv), "--ctx", "32768", "--port", str(PORT)]
            proc = lab.start(command, stdout=out, stderr=out)
        wait_for(proc, PORT)
        used = h00_card.card("mem_info_vram_used")
        row["answers"] = {}
        chat = {"messages": [{"role": "user", "content": "Hi"}]}
        for path, body in (
            ("/", None),
            ("/health", None),
            ("/v1/models", None),
            ("/apply-template", chat),
            ("/tokenize", {"content": "Hi"}),
        ):
            data = None if body is None else json.dumps(body).encode()
            request = urllib.request.Request(
                f"http://127.0.0.1:{PORT}{path}",
                data,
                {"Content-Type": "application/json"},
            )
            with urllib.request.urlopen(request, timeout=10) as reply:
                row["answers"][path] = reply.status
            with urllib.request.urlopen(
                f"http://127.0.0.1:{PORT}/health", timeout=5
            ) as reply:
                state = json.load(reply)
            assert not state["loaded"] and not state["pending"], (path, state)
        time.sleep(2)
        row["card MiB more"] = (h00_card.card("mem_info_vram_used") - used) >> 20
        assert row["card MiB more"] < 256, row["card MiB more"]
        proc.terminate()
        row["exit"] = proc.wait(30)
        assert row["exit"] == 0
        judge(row, lab, read(lab.log(proc), 30), model, before, began)


def logs(cli, srv, model):
    """T08 for the server: inherited test variables and every diagnostic option at once."""
    with check("T08 server logs hold no content of a request") as row, Lab() as lab:
        ready(model)
        lab.env |= {
            "AMD_ENGINE_MODEL": str(model),
            "HF_TOKEN": mark("environment"),
            "AMD_ENGINE_TEST_TOKEN_LOG": str(lab.root / "inherited.jsonl"),
        }
        before, began = manifest(model.parent, 0), time.time()
        client = [
            cli,
            "agent",
            "run",
            "--non-stream",
            "--effort",
            "off",
            "--port",
            PORT,
        ]
        client += ["--workspace", lab.project, f"Repeat this word: {mark('user')}"]
        options = f"--ctx 32768 --diagnostics --round-log {lab.root}/rounds.jsonl"
        command = ["/usr/bin/unshare", "-rn", "/bin/sh", "-c", BOTH, "sh", srv, options]
        command += [lab.root / "server.log", *client]
        done, events = lab.run([str(c) for c in command], timeout=180)
        assert done.returncode == 0, done.stderr
        judge(row, lab, events, model, before, began)
        row["repeated by the model"] = mark("user") in done.stdout
        # The test is worthless unless the logs were written at all.
        assert (lab.root / "rounds.jsonl").stat().st_size
        assert '"prompt_tokens"' in (lab.root / "server.log").read_text()
        found = holders(lab.root, [lab.sessions, lab.logs])
        assert not found, found
        token_log = lab.root / "inherited.jsonl"
        row["token ids written"] = token_log.exists()
        assert not token_log.exists(), (
            f"{len(token_log.read_text())} bytes of reversible token IDs, mode "
            f"{oct(token_log.stat().st_mode & 0o777)}, only because of an inherited variable"
        )
    with (
        check("T08 the token log of parity tests needs its own option") as row,
        Lab() as lab,
    ):
        usage = subprocess.run(
            [srv, "--help"], capture_output=True, text=True, check=True
        ).stdout
        if "--test-token-log" not in usage:
            raise Open("this build knows only the variable")
        ready(model)
        lab.env["AMD_ENGINE_MODEL"] = str(model)
        before, began = manifest(model.parent, 0), time.time()
        client = [
            cli,
            "agent",
            "run",
            "--non-stream",
            "--effort",
            "off",
            "--port",
            PORT,
        ]
        client += ["--workspace", lab.project, "Say ready."]
        options = f"--ctx 32768 --round-log {lab.root}/rounds.jsonl --test-token-log {lab.root}/ids.jsonl"
        command = ["/usr/bin/unshare", "-rn", "/bin/sh", "-c", BOTH, "sh", srv, options]
        command += [lab.root / "server.log", *client]
        done, events = lab.run([str(c) for c in command], timeout=180)
        assert done.returncode == 0, done.stderr
        judge(row, lab, events, model, before, began)
        assert json.loads((lab.root / "ids.jsonl").read_text())["ids"]
        row["mode"] = oct((lab.root / "ids.jsonl").stat().st_mode & 0o777)
        assert row["mode"] == "0o600"
        assert (
            "keeps the content of every answer" in (lab.root / "server.log").read_text()
        )


def weights(model):
    with check("T02 the weights are the documented files after all starts") as row:
        for name, known in SHA.items():
            path = model.with_name(name)
            if not path.exists():
                raise Open(f"no {name}")
            out = subprocess.run(
                ["sha256sum", path], capture_output=True, text=True, check=True
            )
            row[name] = out.stdout.split()[0]
            assert row[name] == known, (name, row[name])
