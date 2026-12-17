"""T05 and T06 of todo/2026-12-16-h00.md: the build is the only installation step. What does it fetch and change?"""

import pathlib
import re
import subprocess

from h00_checks import check
from h00_lab import Lab, changes, manifest, net, starts

PROFILES = (
    ".bashrc",
    ".profile",
    ".config/autostart/other.desktop",
    ".config/systemd/user/other.timer",
)


def toolchain(checkout):
    """cargo and rustc of the pinned toolchain, without the rustup proxies that could install one."""
    found = subprocess.run(
        ["rustup", "which", "cargo"],
        cwd=checkout,
        capture_output=True,
        text=True,
        check=True,
    )
    return pathlib.Path(found.stdout.strip()).parent


def cargo_home(lab, missing=None):
    """A private CARGO_HOME with the crates of this machine, optionally without one of them."""
    real = pathlib.Path.home() / ".cargo/registry"
    own = lab.root / "cargo/registry"
    removed = []
    for part in ("cache", "src"):
        for index in (real / part).iterdir():
            folder = own / part / index.name
            folder.mkdir(parents=True)
            for crate in index.iterdir():
                if missing and crate.name.startswith(f"{missing}-"):
                    removed.append(crate.name)
                else:
                    (folder / crate.name).symlink_to(crate)
    subprocess.run(["/usr/bin/cp", "-r", real / "index", own / "index"], check=True)
    assert bool(removed) == bool(missing)
    return own.parent


def cargo(lab, checkout, *words, missing=None, rules=(), timeout=1500):
    tools = toolchain(checkout)
    lab.env |= {
        "CARGO_HOME": str(cargo_home(lab, missing)),
        "CARGO_TARGET_DIR": str(lab.root / "target"),
        "PATH": f"{tools}:/usr/bin:/bin",
    }
    # An own network namespace without interfaces, so that the observer is not the only barrier.
    command = ["/usr/bin/unshare", "-rn", str(tools / "cargo"), "build", "--release"]
    command += ["--locked", "--offline", *words]
    return lab.run(command, cwd=checkout, rules=rules, timeout=timeout)


def status(checkout):
    return subprocess.run(
        ["/usr/bin/git", "status", "--porcelain", "--ignored"],
        cwd=checkout,
        capture_output=True,
        text=True,
        check=True,
    ).stdout


def build(checkout):
    with (
        check("T05 T06 build with filled crate cache, no network, observed") as row,
        Lab() as lab,
    ):
        for name in PROFILES:
            path = lab.home / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("# belongs to the user\n")
        before = manifest(lab.home), status(checkout)
        done, events = cargo(lab, checkout, "-p", "cli", "-p", "server")
        assert done.returncode == 0, done.stderr[-1500:]
        out = net(events, "external", "name")
        assert not out, out[:3]
        assert not lab.outside(events), lab.outside(events)[:3]
        assert (manifest(lab.home), status(checkout)) == before
        row["events"] = len(events)
        row["programs"] = sorted(
            {
                n if not n.startswith("build-script") else "build scripts"
                for n in (pathlib.Path(e["paths"][0]).name for e in starts(events))
            }
        )
        root = str(lab.root) + "/"
        row["changed folders"] = sorted(
            {
                p.removeprefix(root).split("/")[0]
                for e in changes(events)
                for p in e["paths"]
            }
        )
        row["binaries"] = {
            n: (lab.root / "target/release" / n).stat().st_size
            for n in ("crimson", "crimson-server")
        }
    with check("T05 a missing crate is named, nothing is fetched") as row, Lab() as lab:
        before = status(checkout)
        done, events = cargo(lab, checkout, "-p", "cli", missing="rusqlite")
        row["message"] = done.stderr.strip()[-500:]
        assert done.returncode and "rusqlite" in done.stderr, done.stderr
        assert not net(events, "external", "name") and not lab.outside(events)
        assert status(checkout) == before
    with check("T05 a missing shader compiler is named") as row, Lab() as lab:
        rule = {"name": "none", "calls": ["exec"], "path": "*/glslangValidator"}
        rule |= {"do": "ENOENT", "keep": True}
        done, events = cargo(lab, checkout, "-p", "gpu", rules=[rule])
        lines = [x for x in done.stderr.splitlines() if "glslang" in x]
        row["message"] = lines[:3]
        assert done.returncode and lines, done.stderr[-800:]
        assert not net(events, "external", "name") and not lab.outside(events)


CLIENTS = r"^(ureq|reqwest|curl|isahc|attohttpc|rustls|native-tls|openssl|hickory.*|self_update|sentry.*|opentelemetry.*|git2|ssh2) "
FETCH = r"curl -|wget |urlretrieve|hf_hub_download|snapshot_download|git clone http|pip install|cargo install"


def downloads(checkout):
    """What could fetch something at all. Static, as a tripwire for later build states."""
    with check(
        "T05 neither program links a download, TLS, resolver or update library"
    ) as row:
        features = {"cli": "cli/native,cli/blink", "server": "server/blink"}
        for package, chosen in features.items():
            tree = subprocess.run(
                [
                    toolchain(checkout) / "cargo",
                    "tree",
                    "--locked",
                    "--offline",
                    "-e",
                    "normal",
                ]
                + ["--prefix", "none", "-p", package, "--features", chosen],
                cwd=checkout,
                capture_output=True,
                text=True,
                check=True,
            ).stdout
            row[f"crates in {package}"] = len(set(tree.splitlines()))
            found = re.findall(CLIENTS, tree, re.MULTILINE)
            assert row[f"crates in {package}"] > 50 and not found, found
    with check("T05 scripts that can download, listed for the reader") as row:
        found = subprocess.run(
            [
                "/usr/bin/git",
                "grep",
                "-lE",
                FETCH,
                "--",
                "*.rs",
                "*.py",
                "*.sh",
                "*.yml",
                "tools",
            ]
            + [":!bench/results", ":!tools/harness/h00_*"],
            cwd=checkout,
            capture_output=True,
            text=True,
            check=False,
        ).stdout.split()
        row["files"] = found
        assert not [f for f in found if f.startswith("crates/")], found
