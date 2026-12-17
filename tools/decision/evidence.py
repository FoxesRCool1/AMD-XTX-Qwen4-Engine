"""Local native status facts. No direct answer on an ambiguous or actionable request."""

import hashlib
import re
import subprocess
import time
from pathlib import Path

from common import digest, load, write

QUESTIONS = {
    "hast du es getestet?": ("de", False),
    "did you test it?": ("en", False),
    "funktioniert es jetzt?": ("de", True),
    "does it work now?": ("en", True),
}
RERUN = {"teste es nochmal", "teste es noch mal", "test it again", "rerun the tests"}


def snapshot(project, scope, paths, environment, branch=None):
    """Fingerprint a declared dependency set when it changes. Missing/partial context stays unknown."""
    root = Path(project).resolve(strict=True)

    def git(*args):
        return subprocess.check_output(["git", "-C", str(root), *args])

    if not paths or not scope or not environment or not all(paths):
        raise ValueError("incomplete scope")
    repo = git("rev-parse", "--show-toplevel").decode().strip()
    if Path(repo) != root:
        raise ValueError("use project root")
    head = git("rev-parse", "HEAD").decode().strip()
    raw = git("ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", *sorted(paths))
    h = hashlib.sha256()
    for name in sorted(set(filter(None, raw.split(b"\0")))):
        path = root / name.decode()
        if path.is_symlink() or path.resolve() != path:
            raise ValueError("symlink dependency")
        h.update(name + b"\0")
        if not path.exists():
            h.update(b"removed")
        else:
            h.update(str(path.stat().st_mode).encode())
            with path.open("rb") as f:
                h.update(hashlib.file_digest(f, "sha256").digest())
    if not raw:
        raise ValueError("unknown paths")
    actual = git("symbolic-ref", "--short", "HEAD").decode().strip()
    if branch is not None and actual != branch:
        raise ValueError("branch changed")
    return {
        "project": digest(repo),
        "branch": actual,
        "commit": head,
        "worktree": h.hexdigest(),
        "scope": scope,
        "environment": digest(environment),
        "dependencies": digest(sorted(paths)),
    }


def record(out, state, session, command, selection, result, completed, run_id, kind="test"):
    if not all([session, command, selection, completed, run_id]) or result not in (
        "passed",
        "failed",
        "cancelled",
    ):
        raise ValueError("incomplete evidence")
    if type(completed) is not int or completed <= 0 or completed > time.time():
        raise ValueError("invalid completion time")
    row = {
        "version": 1,
        "state": state,
        "session": session,
        "command": command,
        "selection": selection,
        "result": result,
        "completed": completed,
        "run_id": run_id,
        "kind": kind,
    }
    path = out / (digest([session, run_id]) + ".json")
    if path.exists() and load(path) != row:
        raise ValueError("conflicting provenance")
    write(path, row)
    return row


def status(question, state, session, records, *, trusted=False, native=False):
    q = question.strip().casefold()
    if q.rstrip(".!") in RERUN:
        return {"action": "execute"}
    if q not in QUESTIONS or not native or not trusted or not state or not session:
        return {"action": "baseline"}
    lang, current = QUESTIONS[q]
    unknown = {"action": "unknown", "answer": "Stand unbekannt." if lang == "de" else "Status unknown."}
    keys = ("project", "branch", "commit", "worktree", "scope", "environment", "dependencies")
    if not all(state.get(k) for k in keys):
        return unknown
    relevant = [
        r
        for r in records
        if r.get("session") == session
        and r.get("kind") == "test"
        and all(r.get("state", {}).get(k) == state[k] for k in ("project", "branch", "scope"))
    ]
    if not relevant or any(
        not all(r.get(k) for k in ("run_id", "command", "selection", "completed", "result"))
        or type(r["completed"]) is not int
        or not 0 < r["completed"] <= time.time()
        or r.get("version") != 1
        or not all(r["state"].get(k) for k in keys)
        for r in relevant
    ):
        return unknown
    latest = max(r["completed"] for r in relevant)
    last = [r for r in relevant if r["completed"] == latest]
    if len(last) != 1 or last[0]["result"] not in ("passed", "failed"):
        return unknown
    r = last[0]
    same = r["state"] == state
    if current and not same:
        return unknown
    de = lang == "de"
    revision = (
        ("aktuell" if de else "current") if same else ("früherer Stand" if de else "earlier state")
    )
    verdict = {"passed": "bestanden", "failed": "fehlgeschlagen"}[r["result"]] if de else r["result"]
    return {
        "action": "fact",
        "answer": f"{r['selection']} ({revision}, {r['state']['commit'][:10]}) – {verdict}.",
        "run_id": r["run_id"],
        "current": same,
    }


def import_labels(source, out):
    """Explicit human-reviewed input only. Group session and project before any subsequent training."""
    import json

    for line in source.read_text().splitlines():
        obj = json.loads(line)
        if set(obj) != {
            "consent",
            "reviewer",
            "language",
            "session",
            "project",
            "message",
            "visible_state",
            "intent",
            "expires",
            "id",
        }:
            raise ValueError("unexpected label fields")
        if (
            obj["consent"] is not True
            or obj["language"] not in ("en", "de")
            or not obj["reviewer"]
            or not obj["id"]
            or not all(obj[k] for k in ("project", "session", "message", "visible_state"))
            or type(obj["expires"]) is not int
            or obj["expires"] <= time.time()
        ):
            raise ValueError("human approval required")
        if not re.fullmatch(r"(test_history|current_status|execute|other)", obj["intent"]):
            raise ValueError("invalid intent")
        path = out / (digest(obj["id"]) + ".json")
        if path.exists() and load(path) != obj:
            raise ValueError("duplicate or changed consent")
        write(path, obj)


def native(source, store):
    """Trusted native client event input. Never infer a fresh scope from the message."""
    event = load(source)
    action = event["event"]
    if action == "record":
        if not event.get("scope_verified") or event.get("state_at_start") != snapshot(
            **event["dependencies"]
        ):
            raise ValueError("state changed or unknown during check")
        return record(store, event["state_at_start"], event["session"], **event["test"])
    if action == "status":
        try:
            state = snapshot(**event["dependencies"])
        except (ValueError, OSError, subprocess.SubprocessError):
            state = None
        return status(
            event["question"],
            state,
            event["session"],
            [load(file) for file in store.glob("*.json")],
            native=True,
            trusted=event.get("scope_verified") is True and not event.get("in_progress"),
        )
    if action == "snapshot":
        return snapshot(**event["dependencies"])
    raise ValueError("unsupported event")
