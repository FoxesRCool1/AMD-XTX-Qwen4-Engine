"""SWARM historical regressions. Use only hash-pinned local revisions and fixed edits."""

import difflib
import hashlib
import itertools
import json
import runpy
import subprocess
from dataclasses import dataclass
from pathlib import Path

from client import check
from swarm_http import digest

ROOT = Path(__file__).resolve().parents[2]
FILE = "tools/compare-xtx.py"
TEST = "regression.json"


@dataclass(frozen=True)
class Case:
    revision: str
    sha: str
    requirement: str
    anchor: str
    edits: tuple[str, ...]
    probes: tuple[str, ...]


CASES = {
    "context": Case(
        "590d92d0855f600bb0e602eae15c21568992b982",
        "bb3cca717780e71c3d368082a075e1c9294614380edbc3bb8fb2884cc92de156",
        "Legacy engine metadata may omit ctx. Equal explicit ctx must compare equal "
        "to that legacy run. Reject an explicit ctx disagreeing with n_ctx even if both "
        "runs have the same bad value. Preserve seq_ctx validation.",
        '        and config.pop("seq_ctx",',
        (
            '        and config.get("ctx", meta["n_ctx"]) == meta["n_ctx"]\n',
            '        and config.pop("ctx", meta["n_ctx"]) == meta["n_ctx"]\n',
            '        and config.pop("ctx", None) is not None\n',
        ),
        ("both have ctx=131072", "legacy vs ctx=131072", "both have seq_ctx=65536"),
    ),
    "projector": Case(
        "18b2ae8cf34a8914e0b0b8229c22e2a876c5ff55",
        "be22f708a095bc78cbd1671cdcee6e13836da6043ecd8578efc1574f20c4d825",
        "An absent image_strict_max means false with the projector loaded and null "
        "in text-only mode. Preserve an explicit true, including when comparing two "
        "different modes. Never relax the check on projector presence.",
        '    config.setdefault("park",',
        (
            '    config.setdefault("image_strict_max", None)\n',
            '    config["image_strict_max"] = False if projector else None\n',
            '    config.setdefault("image_strict_max", False if projector else None)\n',
        ),
        (
            "projector, absent vs false",
            "projector, true vs false",
            "text, absent vs absent",
        ),
    ),
}


def get_source(case):
    data = subprocess.check_output(["git", "show", f"{case.revision}:{FILE}"], cwd=ROOT)
    check(hashlib.sha256(data).hexdigest() == case.sha, "unexpected revision")
    return data.decode()


def fixture(module, config):
    names = ("copy", "long", "reason")
    seeds = range(1, 6)
    run = {
        "runner": "bench-endpoint",
        "warmup": True,
        "two_turn": False,
        "sampling": {"cache_prompt": False},
        "prompts": names,
        "seeds": list(seeds),
        "n": 8,
        "workloads": [{"name": p, "sha256": digest(p)} for p in names],
        "server": {"entry": {"meta": {"n_ctx": 131072, "engine": config}}},
    }
    start = {
        "type": "env",
        "system": "fixture",
        "model": {"shards": [{"sha256": h} for h in module["SHARDS"]]},
        "run": run,
    }
    rows = [
        {
            "type": "row",
            "prompt": prompt,
            "seed": seed,
            "gpu": {"power_level": "high"},
            "cache_n": 0,
            "timings": {"image_n": 0},
            "text_hash": "same",
            "prompt_n": 32,
            "predicted_n": 8,
            "finish_reason": "length",
            **{metric: 1 for metric in module["METRICS"]},
        }
        for prompt, seed in itertools.product(names, seeds)
    ]
    end = {"type": "end", "summary": True, "rows": len(rows)}
    return "\n".join(map(json.dumps, [start, *rows, end]))


def matches(module, path, left, right, projector=False):
    def read(options):
        path.write_text(fixture(module, {"mmproj": projector, **options}))
        return module["read"](path, with_mmproj=projector)

    try:
        module["matched"](*read(left), *read(right))
    except ValueError:
        return False
    return True


def expectations(name):
    if name == "context":
        ok = {"ctx": 131072}
        bad = {"seq_ctx": 65536}
        wrong = {"ctx": 65536}
        return [
            (True, ok, ok, False),
            (True, {}, ok, False),
            (False, bad, bad, False),
            (False, wrong, wrong, False),
            (True, {}, {}, False),
        ]
    off = {"image_strict_max": False}
    on = {"image_strict_max": True}
    return [
        (True, {}, off, True),
        (False, on, off, True),
        (True, {}, {}, False),
        (True, {}, {"image_strict_max": None}, False),
        (False, {}, on, True),
    ]


class Snapshot:
    def __init__(self, name, root):
        self.name = name
        self.case = CASES[name]
        self.root = root
        self.original = get_source(self.case)
        check(self.original.count(self.case.anchor) == 1, "anchor changed")
        self.base = digest({FILE: self.case.sha, TEST: None})
        self.calls = {}
        self.versions = {}
        for role in ("source", "A", "B", "merge"):
            tree = root / role
            (tree / "tools").mkdir(parents=True)
            (tree / FILE).write_text(self.original)
            self.versions[role] = self.state(tree)

    def inputs(self):
        src = self.original
        section = src[src.index("    meta = run") : src.index("    signature =")]
        caller = src[src.index("    refs = ") : src.index("    if cloud:\n")]
        return (
            f"Fix {FILE} read(). {self.case.requirement} The reader removes legacy "
            "defaults before comparing the engine dict for exact equality. "
            "Run metadata n_ctx is 131072. Files other than this function and "
            f"{TEST} are immutable. Current implementation and caller follow.\n"
            f"{section}\n{caller}\n"
        )

    def changed(self, edit):
        check(type(edit) is int and 0 <= edit < len(self.case.edits), "edit index")
        return self.original.replace(
            self.case.anchor, self.case.edits[edit] + self.case.anchor
        )

    def evaluate(self, tree, edit=None, probe=None):
        code = self.original if edit is None else self.changed(edit)
        check((tree / FILE).read_text() == code, "unexpected source")
        # The file is the pinned revision or one fixed substitution. No model
        # text is written here. Each parallel role gets its own module name.
        mod = runpy.run_path(str(tree / FILE), run_name=f"comparison_{tree.name}")
        cases = expectations(self.name)
        if probe is not None:
            check(
                type(probe) is int and 0 <= probe < len(self.case.probes), "test index"
            )
            vector = json.loads((tree / TEST).read_text())
            check(vector == list(cases[probe]), "changed regression")
            cases = [vector]
        return all(
            matches(mod, tree / "run.jsonl", a, b, vision) == expected
            for expected, a, b, vision in cases
        )

    def stage(self, role, index, attempt, base):
        check(base == self.base, "stale base")
        check(
            role in ("A", "B") and type(index) is int and 0 <= index < 3,
            "invalid choice",
        )
        check(
            (self.root / "source" / FILE).read_text() == self.original, "stale source"
        )
        key = (base, role, attempt, "test", digest(index))
        tree = self.root / role
        check(self.state(tree) == self.versions[role], "branch conflict")
        if key in self.calls:
            check(self.calls[key][1] == self.state(tree), "changed artifact")
            return self.calls[key][0]
        if role == "A":
            (tree / FILE).write_text(self.changed(index))
            result = self.evaluate(tree, edit=index)
        else:
            (tree / TEST).write_text(json.dumps(expectations(self.name)[index]))
            result = not self.evaluate(tree, probe=index)
        self.versions[role] = self.state(tree)
        self.calls[key] = (result, self.versions[role])
        return result

    def state(self, tree):
        return digest(
            {
                p: (tree / p).read_text() if (tree / p).exists() else None
                for p in (FILE, TEST)
            }
        )

    def merge(self, edit, probe, base):
        check(base == self.base, "stale base")
        check(type(probe) is int and 0 <= probe < len(self.case.probes), "test index")
        tree = self.root / "merge"
        for role in ("source", "A", "B"):
            check(self.state(self.root / role) == self.versions[role], "branch changed")
        check(
            (tree / FILE).read_text() == self.original and not (tree / TEST).exists(),
            "conflict",
        )
        changed = self.changed(edit)
        check((self.root / "A" / FILE).read_text() == changed, "changed A")
        test = (self.root / "B" / TEST).read_text()
        check(test == json.dumps(expectations(self.name)[probe]), "changed B")
        (tree / TEST).write_text(test)
        check(not self.evaluate(tree, probe=probe), "regression must be red")
        (tree / FILE).write_text(changed)
        check(
            self.evaluate(tree, edit, probe) and self.evaluate(tree, edit),
            "regression must be green",
        )
        diff = "".join(
            difflib.unified_diff(
                self.original.splitlines(True),
                changed.splitlines(True),
                fromfile="a/" + FILE,
                tofile="b/" + FILE,
                n=2,
            )
        )
        return diff + f"Added {TEST} with inputs and expected match {test}\n"
