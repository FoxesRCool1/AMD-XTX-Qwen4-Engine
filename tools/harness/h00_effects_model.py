"""T01 and T02 of todo/2026-12-16-h00.md: which model is used, and what changed settings do to it.

Wrong models are small GGUF files written here. The real pair is only linked into the private directory, so a
silent fallback would find it: every failing start has a working model within reach that it must not take."""

import json
import pathlib
import struct

from h00_checks import Open, check
from h00_contract import CLI, SERVER, used, violations
from h00_lab import Lab, difference, manifest
from h00_server import server

PAIR = ("Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf",)
PAIR += (PAIR[0].replace("00001-of", "00002-of"),)
TURN = ["--non-stream", "Say hello."]


def gguf(path, arch="llama"):
    """A well-formed file of another architecture with one small tensor."""

    def text(value):
        return struct.pack("<Q", len(value)) + value.encode()

    body = b"GGUF" + struct.pack("<IQQ", 3, 1, 4)
    body += text("general.architecture") + struct.pack("<I", 8) + text(arch)
    # The same split as the real pair, so that the architecture is what does not fit.
    shard = int(path.name[-19:-14]) - 1
    for key, value in (("no", shard), ("count", 2), ("tensors.count", 2)):
        body += text(f"split.{key}") + struct.pack("<IQ", 10, value)
    body += text(f"tensor_{shard}.weight") + struct.pack("<IQIQ", 1, 8, 0, 0)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(body + bytes(-len(body) % 32) + bytes(32))


def link(model, folder, name=None):
    """The real pair under its own or another name, without a copy."""
    folder.mkdir(parents=True, exist_ok=True)
    for source in (model, model.with_name(PAIR[1])):
        if not source.exists():
            raise Open(f"no model at {source}")
        target = source.name if name is None else source.name.replace("Qwen4", name)
        (folder / target).symlink_to(source)
    return folder / (PAIR[0] if name is None else PAIR[0].replace("Qwen4", name))


def refused(model):
    """(name, files of the case, options, environment, words the error must contain)."""

    def truncated(lab):
        bad = lab.project / "bad" / PAIR[0]
        link(model, bad.parent)
        bad.unlink()
        with model.open("rb") as f:
            bad.write_bytes(f.read(1 << 20))
        return bad

    def garbage(lab):
        bad = truncated(lab)
        bad.write_bytes(b"\0" * 4096)
        return bad

    def second(lab):
        bad = lab.project / "bad" / PAIR[0]
        link(model, bad.parent)
        (bad.parent / PAIR[1]).unlink()
        return bad

    def short_second(lab):
        bad = second(lab)
        with model.with_name(PAIR[1]).open("rb") as f:
            (bad.parent / PAIR[1]).write_bytes(f.read(1 << 20))
        return bad

    def other(lab):
        for name in PAIR:
            gguf(lab.project / "bad" / name)
        return lab.project / "bad" / PAIR[0]

    def folder(lab):
        return other(lab).parent

    def missing(lab):
        return lab.project / "bad" / PAIR[0]

    flag = [
        ("missing file", missing, "keep all readable shards"),
        ("first shard cut off", truncated, "cannot open"),
        ("first shard without GGUF data", garbage, "cannot open"),
        ("second shard missing", second, PAIR[1]),
        ("second shard cut off", short_second, "cannot open"),
        ("other architecture", other, "llama"),
        ("directory with another architecture only", folder, "llama"),
    ]
    for name, make, words in flag:
        for how in ("--model", "AMD_ENGINE_MODEL"):
            yield f"{name}, {how}", make, how, words

    def local(lab):
        for name in PAIR:
            gguf(lab.project / "models" / name)

    yield "models/ holds another architecture, search", local, "search", "llama"


def wrong_models(cli, srv, model):
    for name, make, how, words in refused(model):
        with check(f"T01 {name}: refused, nothing else is used") as row, Lab() as lab:
            # What a silent fallback would find.
            decoy = link(model, lab.home / ".local/share/amd-engine")
            link(model, lab.home / "Downloads")
            path = make(lab)
            options = ["--model", path] if how == "--model" else []
            if how == "--model":
                lab.env["AMD_ENGINE_MODEL"] = str(decoy)
            elif path:
                lab.env[how] = str(path)
            before = left(lab)
            row["messages"] = {}
            for command in (
                [cli, *options, "info"],
                [srv, *options, "--print-config"],
                [srv, *options, "--port", "0"],
            ):
                done, events = lab.run([str(c) for c in command], timeout=30)
                label = f"{pathlib.Path(command[0]).name} {command[-1]}"
                row["messages"][label] = done.stderr.strip()[-300:]
                assert done.returncode not in (0, -9), (label, done.returncode)
                assert words in done.stderr, (label, done.stderr[-400:])
                found = used(lab, events)
                opened = {p for e in events for p in e.get("paths", ()) if ".gguf" in p}
                foreign = {p for p in opened if str(lab.home) in p}
                assert not foreign, (label, foreign)
                assert not violations(CLI["info"], found), (
                    label,
                    violations(CLI["info"], found),
                )
            assert not difference(before, left(lab))


def left(lab):
    """The manifest without what the test environment adds itself."""
    return {
        p: v
        for p, v in manifest(lab.root).items()
        if not p.startswith(("watch", "observed"))
    }


def no_model(cli, srv, model):
    with check("T01 first start without any model") as row, Lab() as lab:
        before = left(lab)
        row["messages"] = {}
        for command, words in (
            ([cli, "info"], "model not found (tried"),
            ([cli, "doctor"], "model not found (tried"),
            ([srv, "--print-config"], "model not found (tried"),
            ([srv, "--port", "0"], "model not found (tried"),
        ):
            done, events = lab.run([str(c) for c in command])
            label = f"{pathlib.Path(command[0]).name} {command[-1]}"
            row["messages"][label] = (done.stdout + done.stderr).strip()[-300:]
            assert words in done.stdout + done.stderr, (label, done)
            # doctor reports the missing model and succeeds, the others cannot go on.
            assert (done.returncode == 0) == (command[-1] == "doctor"), (label, done)
            assert not (bad := violations(CLI["info"], used(lab, events))), (label, bad)
        assert not difference(before, left(lab))
    with check("T01 two matching pairs: asks instead of choosing") as row, Lab() as lab:
        folder = lab.home / ".local/share/amd-engine"
        link(model, folder)
        link(model, folder, "Other")
        done, events = lab.run([str(srv), "--print-config"])
        row["message"] = done.stderr.strip()[-300:]
        assert done.returncode and "Choose one with --model" in done.stderr, done
        assert not violations(CLI["info"], used(lab, events))


def optional_blink(cli, srv, model, blink):
    """A missing optional encoder leaves the ordinary path alone, and says so."""
    with check("T01 server controller without its bundle") as row, Lab() as lab:
        link(model, lab.home / "Downloads")
        for binary in filter(None, (srv, blink and blink[1])):
            for mode, code in (("auto", 0), ("advise", 0), ("enforce", 2)):
                lab.env["AMD_DECISION"] = mode
                lab.env["AMD_DECISION_BUNDLE"] = str(lab.root / "no-bundle")
                done, events = lab.run([str(binary), "--print-config"])
                assert done.returncode == code, (binary, mode, done.stderr)
                if code == 0:
                    row[f"{mode} {pathlib.Path(binary).parts[-4:-2]}"] = json.loads(
                        done.stdout
                    )["decision_fallback"]
                    assert "using deterministic server defaults" in done.stderr
                assert not violations(CLI["info"], used(lab, events))
    for label, binary in (("default", cli), ("Blink", blink and blink[0])):
        with check(f"T01 tool routing without an encoder, {label} build") as row:
            if not binary:
                raise Open("no Blink build given")
            for mode in ("blink", "hybrid", "adaptive"):
                with Lab() as lab:
                    http = server(["Hello."], [])
                    command = [binary, "agent", "run", "--workspace", lab.project]
                    command += ["--tool-routing", mode, "--json"]
                    command += ["--port", http.server_port, *TURN]
                    done, events = lab.run([str(c) for c in command])
                    http.shutdown()
                    found = used(lab, events)
                    row[mode] = {
                        "exit": done.returncode,
                        "said": (done.stderr or done.stdout)[:400],
                    }
                    assert not found["outgoing"], found["outgoing"]
                    if done.returncode == 0:
                        # The fallback has to be visible in the record of the turn.
                        session = next(lab.sessions.rglob("history.sqlite"))
                        row[mode]["fallback noted"] = (
                            b"fallback" in session.read_bytes()
                        )
                    else:
                        assert done.stderr.strip(), done


def settings(cli, srv, model):
    """T02 without the card. h00_effects_card.py repeats the starts with inference."""
    projector = model.with_name("Qwen4-35B-A3B-mmproj-BF16.gguf")
    with check("T02 server settings select the same two files") as row, Lab() as lab:
        link(model, lab.home / "Downloads")
        before = manifest(model.parent, 0), manifest(lab.home)
        variants = [["--ctx", str(n)] for n in (65536, 98304, 131072, 262144)]
        variants += [["--spec", "0"], ["--spec", "3"], ["--kv", "f16"], ["--seqs", "2"]]
        variants += [["--ctx", "65536", "--kv", "q8"], ["--prefill", "split"]]
        if projector.exists():
            variants += [["--mmproj", str(projector)]]
            variants += [["--ctx", "65536", "--spec", "0", "--mmproj", str(projector)]]
        first = None
        for options in [[], *variants, []]:
            done, events = lab.run([str(srv), *options, "--print-config"])
            assert done.returncode == 0, (options, done.stderr)
            config = json.loads(done.stdout)
            chosen = {k: config[k] for k in ("model", "profile", "ngram")}
            first = first or chosen
            assert chosen == first, (options, chosen)
            found = used(lab, events)
            assert not violations(SERVER["--print-config"], found), (options, found)
            opened = {
                pathlib.Path(p).name
                for e in events
                for p in e.get("paths", ())
                if ".gguf" in p
            }
            wanted = {*PAIR} | ({projector.name} if "--mmproj" in options else set())
            assert opened == wanted, (options, opened)
        row["variants"] = len(variants)
        assert (manifest(model.parent, 0), manifest(lab.home)) == before
    with check("T02 agent settings never touch a model") as row, Lab() as lab:
        link(model, lab.home / "Downloads")
        http = server([], [])
        lines = [
            "/profile",
            "/profile instant",
            "/engine context=32k effort=low",
            "/engine plan effort=high",
            "/engine undo",
            "/effort low",
            "/engine thinking=512",
            "Mach 64k und effort low.",
            "Wechsle zu meinem lokalen 8B-Modell.",
            "Nimm das stärkste Modell.",
            "/model",
            "/engine",
        ]
        before = manifest(model.parent, 0)
        command = [cli, "agent", "chat", "--workspace", lab.project, "--json"]
        command += ["--session", "settings", "--port", http.server_port]
        for start in range(2):
            # The second start loads what the first one left behind.
            done, events = lab.run([str(c) for c in command], "\n".join(lines) + "\n")
            assert done.returncode == 0, done.stderr
            told = [json.loads(x) for x in done.stdout.splitlines()]
            assert len(told) == len(lines), done.stdout
            found = used(lab, events)
            opened = [
                e
                for e in events
                if any(p.endswith(".gguf") for p in e.get("paths", ()))
            ]
            assert not opened, opened
            asks = ENGINE_AND_TEMPLATE
            assert not found["outgoing"] and not http.seen, (found, http.seen)
            assert {p for _, _, p in http.log} <= asks, http.log
            row[f"answers {start + 1}"] = [
                "error" if "error" in t else "data" for t in told
            ]
            row["model answer"] = told[-2]["data"]["change"]
        http.shutdown()
        assert manifest(model.parent, 0) == before


ENGINE_AND_TEMPLATE = {"/v1/models", "/health", "/apply-template"}
