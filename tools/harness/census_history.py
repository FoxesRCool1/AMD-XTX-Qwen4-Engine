"""Count persisted agent work without replaying commands or exporting their text."""

import hashlib
import json
import shutil
import sqlite3
import tempfile
from collections import Counter
from contextlib import closing, contextmanager
from dataclasses import dataclass, field
from pathlib import Path

TOOLS = {
    "read_range",
    "list_files",
    "search",
    "apply_patch",
    "write_file",
    "git_diff",
    "run_check",
    "document_read",
    "document_search",
    "read",
    "terminal",
    "patch",
}
STOPS = {
    "complete": "answer",
    "round_limit": "round_limit",
    "tool round limit": "round_limit",
    "token_limit": "token_limit",
    "generation budget exhausted": "token_limit",
    "timeout": "timeout",
    "deadline exceeded": "timeout",
    "cancelled": "cancelled",
    "repeated failure without new evidence": "repeated_failure",
    "incomplete response (length)": "response_length",
    "truncated_or_empty": "truncated_or_empty",
    "invalid_call": "invalid_call",
    "candidate check failed": "candidate_check_failed",
    "reviewer withheld approval": "review_veto",
    "maintainer withheld approval": "maintainer_veto",
    "incomplete": "incomplete",
    "interrupted": "interrupted",
}


@dataclass
class Run:
    # One physical run may contain multiple user turns and concurrent role turns.
    calls: Counter = field(default_factory=Counter)
    ends: Counter = field(default_factory=Counter)
    roles: Counter = field(default_factory=Counter)
    rounds: tuple[int, int] = (0, 0)
    grade: bool | None = None
    unobserved: int = 0
    unstarted: bool = False
    starts: int | None = None

    def add(self, name, outcome, n=1):
        if name not in TOOLS and name != "unspecified":
            raise ValueError("unrecognized tool")
        self.calls[name, outcome] += n

    @property
    def executed(self):
        return sum(n for (_, key), n in self.calls.items() if key != "reused")

    @property
    def failed(self):
        return sum(n for (_, key), n in self.calls.items() if key not in {"ok", "reused"})


def ending(reason):
    if reason.startswith("A changed tests:"):
        return "modified_tests"
    if reason.startswith("unexpected argument "):
        return "invalid_arguments"
    if reason.startswith("missing "):
        return "missing_argument"
    if reason not in STOPS:
        raise ValueError("unrecognized turn ending")
    return STOPS[reason]


def outcome(out):
    if "error" in out:
        message = out["error"].lower()
        if "version conflict" in message:
            return "version_conflict"
        if "old must match exactly once" in message:
            return "no_unique_match"
        if any(
            s in message
            for s in (
                "denied",
                "not permitted",
                "only new regression test paths permitted",
                "read-only",
            )
        ):
            return "denied"
        if "timeout" in message or "deadline" in message or "timed out" in message:
            return "timeout"
        if message.startswith(
            (
                "new file needs",
                "missing ",
                "invalid ",
                "unexpected argument",
                "unknown path",
                "empty query",
            )
        ):
            return "invalid_arguments"
        raise ValueError("unrecognized tool error")
    if out.get("exit") == 124 or out.get("timeout") is True:
        return "timeout"
    if "exit" in out and type(out["exit"]) is not int:
        raise ValueError("missing exit status")
    if out.get("exit", 0) != 0 or out.get("passed") is False:
        return "nonzero_exit"
    return "ok"


@contextmanager
def database(path):
    # A stopped process may leave committed frames only in the WAL.
    # Recover a scratch copy so even its shared-memory file stays untouched.
    wal = Path(str(path) + "-wal")
    with tempfile.TemporaryDirectory() as tmp:
        if wal.exists() and wal.stat().st_size:
            copy = Path(tmp) / path.name
            shutil.copyfile(path, copy)
            shutil.copyfile(wal, Path(str(copy) + "-wal"))
            uri = copy.as_uri() + "?mode=ro"
        else:
            uri = path.resolve().as_uri() + "?mode=ro&immutable=1"
        with closing(sqlite3.connect(uri, uri=True)) as db:
            yield db


def counters(path, key):
    if len(key) != 64 or any(c not in "0123456789abcdef" for c in key):
        raise ValueError("invalid state key")
    data = (path.parent / "objects" / key).read_bytes()
    if hashlib.sha256(data).hexdigest() != key:
        raise ValueError("state digest mismatch")
    counts = json.loads(data)["counters"]
    return counts["tools"], counts.get("reused", 0)


def history(path):
    result = Run(starts=0)
    active = set()
    pending = {}
    batches = {}
    failed = set()
    executed, reused = Counter(), Counter()
    workflow = False
    with database(path) as db:
        for seq, branch, kind, key, data in db.execute(
            "select seq,branch,kind,state,data from events order by seq"
        ):
            if kind == "workflow":
                if active or workflow:
                    raise ValueError("overlapping workflows")
                workflow = True
            elif kind in ("joined", "rejected"):
                if not workflow:
                    raise ValueError("unexpected workflow result")
                if kind == "joined":
                    if active or counters(path, key) != (
                        sum(executed.values()),
                        sum(reused.values()),
                    ):
                        raise ValueError("workflow counter mismatch")
                    result.ends["answer"] += 1
                else:
                    # Rejected parents restore their old counters. Keep branch work.
                    result.ends["rejected:" + ending(json.loads(data)["reason"])] += 1
                    if active:
                        result.roles["workflow_aborted"] += len(active)
                    active.clear()
                workflow = False
            elif kind == "user":
                if branch in active:
                    raise ValueError("overlapping turns")
                active.add(branch)
                batches.pop(branch, None)
            elif kind == "reply":
                batches[branch] = seq
            elif kind in ("turn", "interrupted"):
                active.remove(branch)
                ends = result.roles if workflow else result.ends
                ends["answer" if kind == "turn" else ending(json.loads(data)["error"])] += 1
            elif kind in ("tool_start", "tool_end", "tool_reuse"):
                if branch not in active or branch not in batches:
                    raise ValueError("tool outside a reply")
                tool = json.loads(data)
                pair = branch, tool["id"]
                if kind == "tool_start":
                    if pair in pending:
                        raise ValueError("duplicate tool start")
                    pending[pair] = tool["name"], batches[branch]
                    result.starts += 1
                elif kind == "tool_reuse":
                    result.add(tool["name"], "reused")
                    reused[branch] += 1
                else:
                    if pair not in pending:
                        raise ValueError("orphan tool end")
                    name, batch = pending.pop(pair)
                    label = outcome(tool["output"])
                    result.add(name, label)
                    executed[branch] += 1
                    if label != "ok":
                        failed.add(batch)
            else:
                continue
            if kind in {
                "user",
                "turn",
                "interrupted",
                "reply",
                "tool_start",
                "tool_end",
                "tool_reuse",
            } and counters(path, key) != (executed[branch], reused[branch]):
                raise ValueError("branch counter mismatch")
    if (
        pending
        or result.starts != result.executed
        or sum(reused.values()) + result.starts != result.calls.total()
    ):
        raise ValueError("unreconciled tool events")
    if active or workflow:
        raise ValueError("missing terminal event")
    result.rounds = (len(failed), len(failed))
    result.unstarted = not result.ends
    return result
