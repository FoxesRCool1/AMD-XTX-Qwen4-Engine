"""Read inline and shared session state, verifying each immutable object."""

import hashlib
import json
import shutil
import sqlite3
import tempfile
from contextlib import closing, contextmanager
from pathlib import Path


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


def has_pack(db):
    return (
        db.execute(
            "select 1 from sqlite_schema where type='table' and name='state_objects'"
        ).fetchone()
        is not None
    )


def verified_pack_bytes(db, exclude):
    total = 0
    if has_pack(db):
        for key, body in db.execute("select key,body from state_objects"):
            if hashlib.sha256(body).hexdigest() != key:
                raise ValueError("damaged packed object")
            if key not in exclude:
                total += len(body)
    return total


def read_object(path, db, key):
    if (
        not isinstance(key, str)
        or len(key) != 64
        or any(c not in "0123456789abcdef" for c in key)
    ):
        raise ValueError("invalid state key")
    row = None
    if has_pack(db):
        row = db.execute(
            "select body from state_objects where key=?", (key,)
        ).fetchone()
    data = row[0] if row else (path.parent / "objects" / key).read_bytes()
    if hashlib.sha256(data).hexdigest() != key:
        raise ValueError("state hash mismatch")
    return json.loads(data)


def saved(path, digest):
    with database(path) as db:
        return expand(lambda key: read_object(path, db, key), digest)


def expand(read, digest):
    result = read(digest)
    lists = {"messages", "tests"}
    fields = {
        "base",
        "tree",
        "book",
        "task",
        "context",
        "cache",
        "omitted",
        "attachments",
    }
    for field, key in result.pop("parts", {}).items():
        if field in result or field not in fields | lists:
            raise ValueError("unexpected shared field")
        value = read(key)
        if field in lists:
            values = []
            while True:
                if not isinstance(value, list) or len(value) != 2:
                    raise ValueError("invalid list link")
                previous, item = value
                values.append(item)
                if previous is None:
                    break
                value = read(previous)
            value = values[::-1]
        result[field] = value
    # Match the persisted State and Counts defaults after resolving parts.
    for field in ("omitted", "attachments"):
        result.setdefault(field, [])
    if "counters" in result:
        for name in ("searches", "reused", "pair_rounds", "sibling_rounds"):
            result["counters"].setdefault(name, 0)
    return result
