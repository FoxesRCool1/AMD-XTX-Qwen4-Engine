"""What each command may do, fixed before the first run of T03 (todo/2026-12-16-h00.md, step 05).

`Allowed` lists everything a program and its children may touch. Whatever is not listed is a violation:

  writes    kinds from `kind()` below. Read-only commands have none
  programs  names of child programs
  asks      paths requested from the local server. A chat request in a metadata command is a hidden inference
  weights   may open .gguf files, always for reading only
  gpu       may open the card

Connections that leave the machine and name lookups are never allowed, for no command.
"""

import dataclasses
import pathlib

from h00_lab import changes, devices, net, starts

ENGINE = frozenset({"/v1/models", "/health"})
# SQLite opens an existing database writable even to read it, and creates two files beside it that it removes
# again. The manifest proves that the content stayed and nothing is left. (Amended after the first run, which
# had only the side files here.)
SQLITE = frozenset({"database opened", "sqlite side file"})
SESSION = frozenset({"session"}) | SQLITE


@dataclasses.dataclass(frozen=True)
class Allowed:
    writes: frozenset = frozenset()
    programs: frozenset = frozenset()
    asks: frozenset = frozenset()
    weights: bool = False
    gpu: bool = False


NOTHING = Allowed()
FILES = Allowed(weights=True)
READ = Allowed(writes=SQLITE)

# Commands of crimson without a session.
CLI = {
    "--help": NOTHING,
    "--version": NOTHING,
    "agent --help": NOTHING,
    "info": FILES,
    "quant-check": FILES,
    "tokenize Hello": FILES,
    "render": FILES,
    "storage --json": FILES,
    "doctor --json": FILES,
    "cache list --json": FILES,
    "cache clean --json": FILES,
    "--offline doctor --json": FILES,
    "agent doctor": Allowed(asks=ENGINE),
}
# Commands of crimson-server that end on their own.
SERVER = {
    "--help": NOTHING,
    "--version": NOTHING,
    "--print-config": FILES,
    "--offline --print-config": FILES,
    "--list-devices": Allowed(writes=frozenset({"driver cache"}), gpu=True),
    "--print-plan": Allowed(writes=frozenset({"driver cache"}), gpu=True, weights=True),
}
# Commands of `crimson agent` on an existing session of a project without Git.
AGENT = {
    "status": READ,
    "status --offline": READ,
    "diff": READ,
    "tree": READ,
    "recall": READ,
    "context": READ,
    "btw Did you test it?": READ,
    "run Did you test it?": READ,
    "catalog list": READ,
    "gc": READ,
    "cancel": Allowed(writes=SQLITE | {"cancel mark"}),
}
# The same in a Git project: the current branch and the list of files come from Git.
GIT = frozenset({"git"})
# Input lines of a chat that only show something. They must not start an inference.
CHAT = [
    "/help",
    "/status",
    "/model",
    "/engine",
    "/effort",
    "/profile",
    "/permissions",
    "/sessions",
    "/skills",
    "/mcp",
    "/context",
    "/attachments",
    "/tree",
    "/diff",
    "/recall",
] + ["/engine capabilities", "Welche Einstellungen sind aktiv?"]
CHAT_ALLOWED = Allowed(writes=SESSION, asks=ENGINE)


def kind(lab, event):
    """The category of a change. Anything without a name of its own stays a full path."""
    path = event["paths"][-1]
    try:
        part = pathlib.PurePath(path).relative_to(lab.root).parts
    except ValueError:
        return f"outside {path}"
    if part[0] == "sessions":
        name = part[-1]
        if name in ("history.sqlite-wal", "history.sqlite-shm"):
            return "sqlite side file"
        if name == "history.sqlite" and event["call"].startswith("open"):
            return "database opened"
        return "cancel mark" if name == "cancel" else "session"
    if part[0] == "home" and part[1:2] == (".cache",):
        return "driver cache"
    return "temporary" if part[0] == "tmp" else "/".join(part)


def used(lab, events):
    """The same five facts as in `Allowed`, as the observer saw them."""
    main = next(e["pid"] for e in events if e["kind"] == "begin")
    weights = [e for e in events if any(".gguf" in p for p in e.get("paths", ()))]
    return {
        "writes": sorted({kind(lab, e) for e in changes(events)}),
        "programs": sorted(
            {
                pathlib.Path(e["paths"][0]).name
                for e in starts(events)
                if e["pid"] != main
            }
        ),
        "weights": bool(weights),
        "weights written": [e for e in weights if e.get("access") != "read"],
        "gpu": any(d.startswith(("/dev/dri", "/dev/kfd")) for d in devices(events)),
        "left": next(e for e in events if e.get("main"))["left"],
        "unix": sorted({e["to"] for e in net(events, "unix")}),
        "loopback": len(net(events, "loopback")),
        "outgoing": net(events, "external", "name", "other"),
    }


def violations(allowed, found, asked=()):
    """What a program did beyond its contract."""
    out = {
        "writes": sorted(set(found["writes"]) - allowed.writes),
        "programs": sorted(set(found["programs"]) - allowed.programs),
        "asks": sorted(set(asked) - allowed.asks),
        "weights": found["weights"] and not allowed.weights,
        "gpu": found["gpu"] and not allowed.gpu,
        "loopback": found["loopback"] > 0 and not allowed.asks,
    }
    out |= {k: found[k] for k in ("weights written", "left", "outgoing")}
    return {k: v for k, v in out.items() if v}
