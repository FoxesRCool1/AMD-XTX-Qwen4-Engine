"""Collects the checks of a test program for todo/2026-12-16-h00.md as JSON lines.

PASS, FAIL or OPEN. A block that raises `Open` could not be executed on this machine, and one whose observer
was incomplete proves nothing: both are OPEN, never passed."""

import contextlib
import json
import pathlib
import subprocess
import time

from h00_lab import Incomplete

rows = []


class Open(Exception):
    """The check cannot run here. The message says what is missing."""


@contextlib.contextmanager
def check(name):
    """One check. The block adds its numbers to the yielded row and fails with an exception."""
    row = {"check": name, "result": "PASS"}
    start = time.monotonic()
    try:
        yield row
    except (Open, Incomplete) as e:
        row |= {"result": "OPEN", "why": str(e)[:2000]}
    except (AssertionError, OSError, LookupError, StopIteration, ValueError) as e:
        row |= {"result": "FAIL", "why": f"{type(e).__name__}: {e}"[:2000]}
    except subprocess.SubprocessError as e:
        row |= {"result": "FAIL", "why": f"{e} {e.stderr or ''}"[:2000]}
    row["seconds"] = round(time.monotonic() - start, 2)
    rows.append(row)
    print(f"{row['result']} {name} {row.get('why', '')}".rstrip(), flush=True)


def finish(out=None):
    """Writes the rows and returns the exit code: 1 after a FAIL, 3 if something is OPEN."""
    if out:
        text = "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows)
        pathlib.Path(out).write_text(text)
    found = {r["result"] for r in rows}
    print(
        ", ".join(f"{sum(r['result'] == s for r in rows)} {s}" for s in sorted(found))
    )
    return 1 if "FAIL" in found else 3 if "OPEN" in found else 0
