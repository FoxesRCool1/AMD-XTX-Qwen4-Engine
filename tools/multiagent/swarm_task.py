"""SWARM fixture v2. A small isolated regression, with no executable model output."""

import difflib
import json
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

from client import Client, check, report
from swarm import body, message
from swarm_http import digest, render, stream

SOURCE = "def admissible(used, limit):\n    return used < limit\n"
BASE = {"quota.py": SOURCE, "cases.json": "[[1,2,true],[3,2,false]]\n"}
CONTRACT = (
    "quota.py admissible(used, limit) must accept exactly when used does not exceed "
    "limit. Public signature and current cases are immutable. Change only the comparison. "
    "Add one case in cases.json. The caller passes the post-allocation count."
)
CHOICES = ("<", "<=", ">", ">=", "==", "!=")


def snapshot(files):
    return digest([(k, digest(v)) for k, v in sorted(files.items())])


def read(root):
    return {f: (root / f).read_text() for f in BASE}


def write(root, files):
    root.mkdir()
    for f, source in files.items():
        (root / f).write_text(source)


@dataclass(frozen=True)
class Artifact:
    base: str
    node: str
    path: str
    updated: str
    attempt: int = 1

    def apply(self, tree, pristine):
        # Verify the immutable base AND the expected state after earlier disjoint edits.
        check(self.base == snapshot(read(pristine)), "stale snapshot")
        check(self.path == {"A": "quota.py", "B": "cases.json"}[self.node], "scope")
        check(
            (tree / self.path).read_text() == (pristine / self.path).read_text(),
            "conflict",
        )
        (tree / self.path).write_text(self.updated)

    def diff(self):
        return "".join(
            difflib.unified_diff(
                BASE[self.path].splitlines(True),
                self.updated.splitlines(True),
                fromfile="a/" + self.path,
                tofile="b/" + self.path,
            )
        )


def candidate(node, value, base):
    if node == "A":
        check(isinstance(value, str) and value in CHOICES, "invalid comparator")
        return Artifact(base, node, "quota.py", SOURCE.replace(" < ", f" {value} "))
    check(node == "B" and isinstance(value, list) and len(value) == 3, "invalid test")
    x, limit, expected = value
    check(
        type(x) is int
        and type(limit) is int
        and type(expected) is bool
        and 0 <= x <= 1000
        and 0 <= limit <= 1000
        and expected == (x <= limit),
        "bad oracle",
    )
    cases = json.loads(BASE["cases.json"])
    return Artifact(base, node, "cases.json", json.dumps(cases + [value]) + "\n")


def tests(tree):
    files = read(tree)
    # Strict finite grammar, no model-written Python or shell is ever executed.
    import operator

    ops = dict(
        zip(
            CHOICES,
            [
                operator.lt,
                operator.le,
                operator.gt,
                operator.ge,
                operator.eq,
                operator.ne,
            ],
            strict=True,
        )
    )
    [op] = [op for op in ops if files["quota.py"] == SOURCE.replace(" < ", f" {op} ")]
    cases = json.loads(files["cases.json"])
    check(cases[:2] == json.loads(BASE["cases.json"]), "changed test criteria")
    return int(any(ops[op](a, b) != ok for a, b, ok in cases))


class Integration:
    def __init__(self, path):
        self.base = snapshot(BASE)
        self.root = path
        self.calls = {}
        for name in ("source", "A", "B", "merge"):
            write(path / name, BASE)

    def stage(self, a, dest):
        check(dest in (a.node, "merge") and a.node in ("A", "B"), "invalid destination")
        check(a.base == self.base, "invalid base")
        key = ("quota-v2", a.node, a.attempt, dest, digest(a.diff()))
        if key in self.calls:
            check(snapshot(read(self.root / "source")) == self.base, "stale snapshot")
            check(
                (self.root / dest / a.path).read_text() == a.updated, "changed artifact"
            )
            return self.calls[key]
        a.apply(self.root / dest, self.root / "source")
        status = tests(self.root / dest)
        self.calls[key] = status
        return status

    def verify(self, a, b):
        check(self.stage(b, "B") == 1, "test must fail on base")
        check(self.stage(a, "A") == 0, "existing regression")
        check(self.stage(b, "merge") == 1, "integration reproducer")
        check(self.stage(a, "merge") == 0, "not fixed")
        check(read(self.root / "source") == BASE, "fixture changed")
        check(
            read(self.root / "merge") == {a.path: a.updated, b.path: b.updated},
            "changed merge",
        )
        check(tests(self.root / "merge") == 0, "recheck")
        return a.diff() + b.diff()


def run(c, width, hints, delay, arm="graph"):
    with (
        tempfile.TemporaryDirectory() as tmp,
        ThreadPoolExecutor(width) as jobs,
        ThreadPoolExecutor(2) as tools,
    ):
        work = Integration(Path(tmp))
        start = time.monotonic()
        prefix = (
            "Return JSON only. No markdown. "
            + CONTRACT
            + "\n"
            + SOURCE
            + "\nExisting test cases: "
            + BASE["cases.json"]
            + "\n"
        )
        rows = []

        def ask(node, task, attempt=1, done=()):
            b = body(c, message(prefix + task), 448 if arm == "solo" else 128)
            b["chat_template_kwargs"] = {"enable_thinking": False}
            ids = render(c, b)
            if hints:
                b["swarm"] = {
                    "workflow": 7,
                    "branch": node,
                    "soon": node == "P" and not done,
                    "finished": list(done),
                }
            answer, row = stream(c, b, ids)
            row.update(
                workflow="quota-v2",
                node=node,
                base=work.base,
                attempt=attempt,
                end_s=time.monotonic() - start,
            )
            rows.append(row)
            report(**row)
            try:
                return json.loads(answer["content"])
            except json.JSONDecodeError:
                raise ValueError("invalid result format") from None

        def stage(a):
            time.sleep(delay)
            return work.stage(a, a.node)

        def child(node):
            task = {
                "A": 'Propose the fix. Reply with {"op":"the replacement comparator"}.',
                "B": 'Find a failing boundary test. Reply with {"case":[used,limit,expected]}.',
            }
            for n in (1, 2):
                try:
                    value = ask(node, task[node], n)["op" if node == "A" else "case"]
                    a = candidate(node, value, work.base)
                    if node == "B":
                        check(value[0] == value[1], "not a reproducer")
                    else:
                        check(value == "<=", "fails invariant")
                    return Artifact(a.base, node, a.path, a.updated, n)
                except (KeyError, TypeError, AssertionError, ValueError):
                    if n == 2:
                        raise
                    task[node] += (
                        " Recheck equality and return only the requested JSON."
                    )

        if arm != "graph":
            if arm == "direct":
                # Exhaust the six legal operators against the same finite oracle.
                # No GPU, HTTP, arbitrary code execution or timed network delay.
                inputs = [(x, y, x <= y) for x in range(3) for y in range(3)]
                original = next(t for t in inputs if (t[0] < t[1]) != t[2])
                op = None
                for choice in CHOICES:
                    tree = Path(tmp) / ("choice" + str(CHOICES.index(choice)))
                    write(
                        tree,
                        {
                            "quota.py": candidate("A", choice, work.base).updated,
                            "cases.json": json.dumps(
                                json.loads(BASE["cases.json"]) + inputs
                            ),
                        },
                    )
                    if tests(tree) == 0:
                        op = choice
                        break
                values = {"op": op, "case": list(original)}
            else:
                task = (
                    "Propose the fix and one failing test. Reply with "
                    '{"op":"replacement comparator","case":[used,limit,expected]}.'
                )
                values = ask("P", task)
                a = candidate("A", values["op"], work.base)
                b = candidate("B", values["case"], work.base)
                if work.stage(a, "A") != 0 or work.stage(b, "B") != 1:
                    time.sleep(delay)
                    report(
                        kind="retry",
                        node="P",
                        attempt=1,
                        base=work.base,
                        reason="test failed",
                    )
                    retry = Path(tmp) / "retry"
                    retry.mkdir()
                    work = Integration(retry)
                    values = ask(
                        "P",
                        task + " The previous patch failed verification. "
                        "Check admissible(1,2), admissible(3,2) and the equality case. "
                        "Both less than and equal counts must be accepted.",
                        2,
                    )
            a = candidate("A", values["op"], work.base)
            b = candidate("B", values["case"], work.base)
            if arm == "solo":
                for job in [tools.submit(stage, v) for v in (a, b)]:
                    job.result()
            patch = work.verify(a, b)
            check(values["op"] == "<=", "invariant")
            elapsed = time.monotonic() - start
            report(
                kind="summary",
                workflow="quota-v2",
                arm=arm,
                verified=True,
                green_s=elapsed,
                reviewed_s=elapsed,
                patch_sha256=digest(patch),
                generated=sum(r["timings"]["predicted_n"] for r in rows),
                read=sum(r["timings"]["prompt_n"] for r in rows),
                drained=c.drained() if c else None,
            )
            return
        # Freeze the file and test scope before dispatch. No fifth session.
        proposal = ask(
            "P",
            "Identify the target and equality rule. Return "
            '{"symbol":"function name","equal_allowed":true or false}.',
        )
        check(proposal == {"symbol": "admissible", "equal_allowed": True}, "contract")
        futures = {k: jobs.submit(child, k) for k in "AB"}
        staged = {}
        from concurrent.futures import as_completed

        for future in as_completed(futures.values()):
            a = future.result()
            staged[a.node] = tools.submit(stage, a)
        a, b = [futures[k].result() for k in "AB"]
        for artifact in (a, b):
            status = staged[artifact.node].result()
            report(
                workflow="quota-v2",
                node=artifact.node,
                attempt=artifact.attempt,
                base=work.base,
                status="reproduced" if status else "candidate",
                evidence=[
                    {
                        "path": artifact.path,
                        "lines": [1, 2],
                        "digest": digest(BASE[artifact.path]),
                    }
                ],
                artifact=digest(artifact.diff()),
                test={"command": "quota", "exit": status},
                unresolved=[],
            )
        patch = work.verify(a, b)
        green = time.monotonic() - start
        release = [
            {"branch": r["node"], "generation": r["timings"]["swarm"]["generation"]}
            for r in rows
            if hints and r["node"] in "AB"
        ]
        verdict = ask(
            "C",
            "Regression red on base and green with this diff:\n"
            + patch
            + '\nIs it correct? Return {"approve":true or false}.',
            done=release,
        )
        check(verdict == {"approve": True}, "review rejected")
        final = ask(
            "P",
            "Regression red then green. Review approved.\n"
            + patch
            + '\nReturn a JSON object with boolean "accept" and string "op". Copy only the comparator symbol from the new return line into "op".',
            done=release,
        )
        check(final == {"accept": True, "op": "<="}, "join rejected")
        check(work.verify(a, b) == patch, "changed candidate")
        report(
            kind="summary",
            workflow="quota-v2",
            verified=True,
            arm="hints" if hints else ("serial" if width == 1 else "pair"),
            first_change_s=min(r["end_s"] for r in rows if r["node"] == "A"),
            green_s=green,
            reviewed_s=time.monotonic() - start,
            patch_sha256=digest(patch),
            generated=sum(r["timings"]["predicted_n"] for r in rows),
            read=sum(r["timings"]["prompt_n"] for r in rows),
            drained=c.drained(),
        )


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--live", action="store_true")
    parser.add_argument("--arm", choices=["graph", "solo", "direct"], default="graph")
    parser.add_argument("--port", type=int, default=8090)
    parser.add_argument("--width", type=int, choices=[1, 2], default=2)
    parser.add_argument("--hints", action="store_true")
    parser.add_argument("--tool-delay", type=float, default=0.1)
    args = parser.parse_args()
    if args.arm == "direct":
        run(None, 1, False, 0, "direct")
    else:
        if not args.live or not 1 <= args.port <= 65535 or args.tool_delay < 0:
            parser.error("use --live with a fresh dedicated server")
        client = Client(args.port)
        if args.hints:
            check(
                client.meta.get("swarm") in ("shadow", "on"), "start an opt-in server"
            )
        check(
            args.arm == "solo" or args.width <= client.meta["seqs"], "too many clients"
        )
        run(client, args.width, args.hints, args.tool_delay, args.arm)
