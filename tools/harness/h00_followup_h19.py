"""Reconcile a fresh, guarded H19 candidate run with the recorded C sessions."""

import json
import sys
from itertools import product
from pathlib import Path

import h19
import h19_report
from h00_29_measure import BUILDS
from session_state import database, read_object


def compare(root):
    live = root / "live"
    guard = live / "guard-0"
    build = json.loads((live / "build.json").read_text())
    for name in ("after-cli", "server", "h19.py"):
        path = Path(h19.__file__) if name == "h19.py" else root / name
        assert h19.digest(path) == build[name]
    assert not (guard / "diagnostic.log").read_bytes()
    assert (
        (guard / "build").read_text().split()[0] == build["server"] == BUILDS["server"]
    )
    config = json.loads((guard / "models").read_text())["data"][0]["meta"]["engine"]
    reference = Path("bench/results/H00-20261216/step29/h19.jsonl")
    rows = [json.loads(line) for line in reference.read_text().splitlines()]
    for depth, files in product(h19.DEPTHS, h19.SIZES):
        tag = f"{depth}-{files}-after"
        (baseline,) = [row for row in rows if row["case"] == tag]
        assert baseline["arm"] == "C" and baseline["build"] == BUILDS["C"]
        assert all(config[k] == v for k, v in baseline["settings"].items())
        current = h19_report.cell(live, depth, files, "after")
        errors = h19_report.compare(baseline, current, depth)
        if current["setup_cached"] != 0:
            errors.append("setup")
        (path,) = (live / tag).glob("state/**/history.sqlite")
        end = json.loads((live / tag / "turns.jsonl").read_text().splitlines()[0])[
            "commit"
        ]
        with database(path) as db:
            actual = []
            bindings = set()
            for seq, kind, data, key in db.execute(
                "select seq,kind,data,state from events order by seq"
            ):
                if kind == "reply":
                    usage = json.loads(data)["usage"]
                    actual.append(
                        [
                            usage["prompt_tokens"],
                            usage["prompt_tokens_details"]["cached_tokens"],
                        ]
                    )
                if seq > end:
                    bindings.add(read_object(path, db, key)["binding"])
            assert len(bindings) == 1 and len(bindings.pop()) == 64
            journal = db.execute(
                "select sum(length(cast(body as blob))+length(digest)) from journal where seq>?",
                (end,),
            ).fetchone()[0]
        if actual != baseline["actual"]:
            errors.append("actual")
        yield dict(
            case=tag,
            size=depth,
            build=build["after-cli"],
            server=build["server"],
            baseline=baseline["build"],
            before=baseline["ratio"],
            journal_bytes=journal,
            actual=actual,
            reason=errors,
            status="FAIL" if errors else "PASS",
            **current,
        )


if __name__ == "__main__":
    failed = False
    for row in compare(Path(sys.argv[1]).resolve()):
        print(json.dumps(row, allow_nan=False))
        failed |= bool(row["reason"])
    sys.exit(int(failed))
