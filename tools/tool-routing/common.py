"""Paths, labelled requests, splits and the Rust ranker. No network, no model."""

import hashlib
import json
import os
import re
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
CONFIG = REPO / "configs/tool-routing"
CATALOG = CONFIG / "catalog.json"
RUNS = REPO / "runs/tool-routing"
BIN = Path(os.getenv("TOOL_ROUTING_BIN", REPO / "target/release/tool-routing"))
CLI = Path(os.getenv("HARNESS_CLI", REPO / "target/release/amd-engine"))
SHARES = (("train", 0.55), ("calibration", 0.2), ("validation", 1.0))


def assets():
    """Installed encoder files: the variable, this tree, or the main checkout. Never a download."""
    if path := os.getenv("AMD_DECISION_ASSETS"):
        return Path(path)
    common = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
                            cwd=REPO, capture_output=True, text=True, check=False).stdout.strip()
    for root in (REPO, Path(common).parent):
        if (root / "runs/decision/assets/model.safetensors").is_file():
            return root / "runs/decision/assets"
    return None


def sha(data):
    if isinstance(data, Path):
        data = data.read_bytes()
    elif not isinstance(data, bytes):
        data = json.dumps(data, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()
    return hashlib.sha256(data).hexdigest()


def requests():
    """One row per wording. `needs` lists every accepted set of tools."""
    catalog = json.loads(CATALOG.read_text())
    home = {t["name"]: s["name"] for s in catalog["servers"] for t in s["tools"]}
    rows, problem = [], 0
    for line in (CONFIG / "queries.txt").read_text().splitlines():
        if not line or line.startswith("#"):
            continue
        tools, *texts = [part.strip() for part in line.split("|")]
        problem += 1
        sets = [] if tools == "-" else [
            [f"{home[t]}/{t}" for t in option.split("+")] for option in tools.split("/")]
        sources = sorted({i.split("/")[0] for s in sets for i in s})
        for kind, text in zip(("de", "en", "hard"), texts):
            if text:
                rows.append({"id": f"q{problem:03}-{kind}", "problem": problem, "kind": kind,
                             "query": text, "needs": sets, "sources": sources})
    return rows


def words(text):
    return " ".join(sorted(set(re.findall(r"\w+", text.lower()))))


def split():
    """Whole families stay together. Families linked by one request are one group."""
    rows = requests()
    parent = {}

    def find(x):
        parent.setdefault(x, x)
        while parent[x] != x:
            x = parent[x]
        return x

    for row in rows:
        for other in row["sources"][1:]:
            parent[find(other)] = find(row["sources"][0])
    for row in rows:
        row["group"] = find(row["sources"][0]) if row["sources"] else f"none-{row['problem']}"
    groups = sorted({r["group"] for r in rows}, key=lambda g: sha(f"tool-split-1:{g}".encode()))
    size = {g: sum(r["group"] == g for r in rows) for g in groups}
    where, done = {}, 0
    edges, total = [], 0.0
    for name, share in SHARES:
        total = min(1.0, total + share) if name != "validation" else 1.0
        edges.append((name, total))
    for g in groups:
        where[g] = next(name for name, edge in edges if done < edge * len(rows) or edge == 1.0)
        done += size[g]
    for row in rows:
        row["split"] = where[row["group"]]
    return rows


def manifest(rows):
    return {"version": 1, "rule": "tool-split-1",
            "inputs": {p: sha(CONFIG / p) for p in ("catalog.txt", "queries.txt")},
            "splits": {name: {"groups": sorted({r["group"] for r in rows if r["split"] == name}),
                              "requests": [r["id"] for r in rows if r["split"] == name]}
                       for name, _ in SHARES}}


def verify(data=None):
    """Stop before any evaluation if inputs changed or a group sits in two splits."""
    rows = split()
    saved = data or json.loads((CONFIG / "splits.json").read_text())
    digest = saved.pop("sha256")
    if sha(saved) != digest:
        raise ValueError("split manifest was edited")
    if saved["inputs"] != manifest(rows)["inputs"]:
        raise ValueError("requests or catalog changed after the split was frozen")
    seen = {}
    for name, part in saved["splits"].items():
        for key in [("group", g) for g in part["groups"]] + [("id", i) for i in part["requests"]]:
            if seen.setdefault(key, name) != name:
                raise ValueError(f"{key} is in {seen[key]} and {name}")
    known = {}
    for row in rows:
        text = words(row["query"])
        if known.setdefault(text, row["split"]) != row["split"]:
            raise ValueError(f"the same request is in two splits: {row['id']}")
        if row["id"] not in saved["splits"][row["split"]]["requests"]:
            raise ValueError(f"{row['id']} moved")
    return rows


def rank(rows, mode, k=5, budget=1 << 20, bundle=None, features=False, catalog=CATALOG):
    """The ranking and selection the agent uses, from the release binary."""
    cmd = [BIN, "rank", catalog]
    if mode != "bm25":
        if not (path := assets()):
            raise FileNotFoundError("encoder assets are not installed")
        cmd += ["--assets", path]
    if bundle:
        cmd += ["--bundle", bundle]
    if features:
        cmd.append("--features")
    lines = "".join(json.dumps({"query": r["query"], "mode": mode, "k": k, "budget": budget}) + "\n"
                    for r in rows)
    out = subprocess.run(cmd, input=lines, capture_output=True, text=True, check=True).stdout
    return [json.loads(line) for line in out.splitlines()]


if __name__ == "__main__":
    data = manifest(split())
    data["sha256"] = sha({k: v for k, v in data.items()})
    (CONFIG / "splits.json").write_text(json.dumps(data, indent=1) + "\n")
    print({k: (len(v["groups"]), len(v["requests"])) for k, v in data["splits"].items()})
