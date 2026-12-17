#!/usr/bin/env python3
"""Code measurements of one build state for todo/2026-12-16-h00.md (Q01, repeated after each refactoring).

  python3 -B tools/harness/h00_quality.py CHECKOUT [--coverage FILE] >quality.json

Function length, complexity and nesting come from Clippy, so from the real syntax tree, for every
optional feature. Module edges and public symbols are text matches and marked as estimates. Coverage
is optional: the JSON of `llvm-cov export` for the Rust host tests (see docs/harness/h00-06/baseline.md).
Nothing here is a limit. The numbers show where to look and are compared between A, B and C.
"""

import argparse
import collections
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile

FEATURES = (
    "cli/native,cli/blink,cli/h20-demo,server/blink,server/transfer-profile,routing/blink,"
    "engine/xtx-sparse,engine/causal-prefill,engine/independent-prefill,engine/kernel-tuning,"
    "engine/moe-trace,engine/qsa-trace,gpu/blocking-wait"
)
LINTS = ["too_many_lines", "cognitive_complexity", "excessive_nesting"]
NESTING = 4
GRAPHED = ("agent", "server", "engine")


def run(root, *command, **extra):
    env = {**os.environ, **extra}
    return subprocess.run(
        command, cwd=root, env=env, check=True, capture_output=True, text=True
    ).stdout


def functions(root, sources):
    """One row per production function, with Clippy's line count and complexity."""
    with tempfile.TemporaryDirectory() as conf:
        pathlib.Path(conf, "clippy.toml").write_text(
            "too-many-lines-threshold = 0\ncognitive-complexity-threshold = 0\n"
            f"excessive-nesting-threshold = {NESTING}\n"
        )
        out = run(
            root,
            *(
                "cargo",
                "clippy",
                "--workspace",
                "--locked",
                "--offline",
                "--message-format=json",
            ),
            *("--features", FEATURES, "--", "-A", "clippy::all"),
            *(a for lint in LINTS for a in ("-W", f"clippy::{lint}")),
            CLIPPY_CONF_DIR=conf,
            CARGO_TARGET_DIR=str(root / "target/h00-quality"),
        )
    rows, nested = {}, collections.defaultdict(set)
    for line in out.splitlines():
        message = json.loads(line)
        if message["reason"] != "compiler-message" or not message["message"]["code"]:
            continue
        message = message["message"]
        lint = message["code"]["code"].removeprefix("clippy::")
        span = next((s for s in message["spans"] if s["is_primary"]), None)
        if lint not in LINTS or not span or span["file_name"] not in sources:
            continue
        path, at = span["file_name"], span["line_start"]
        if lint == "excessive_nesting":
            nested[path].add(at)
            continue
        value = int(re.search(r"\((\d+)/", message["message"])[1])
        rows.setdefault((path, at), {"complexity": 0, "lines": 0})[
            "lines" if lint == "too_many_lines" else "complexity"
        ] = value
    result = []
    for (path, at), row in rows.items():
        text = sources[path]
        head = text[at - 1]
        name = re.search(r"\bfn (\w+)", " ".join(text[at - 1 : at + 3]))
        if not name:
            continue  # closures are part of the function around them
        # rustfmt closes an item with a brace in the column where the item starts.
        indent = re.match(r"\s*", head)[0]
        end = (
            next(
                (n for n in range(at, len(text)) if text[n].startswith(indent + "}")),
                at - 1,
            )
            + 1
        )
        if head.rstrip().endswith("}"):
            end = at
        deep = sum(at <= n <= end for n in nested[path])
        result.append(
            {
                "file": path,
                "line": at,
                "end": end,
                "function": name[1],
                **row,
                "deep_blocks": deep,
            }
        )
    return sorted(result, key=lambda r: (r["file"], r["line"]))


def components(graph):
    """Strongly connected groups of more than one node (Tarjan)."""
    index, low, stack, on, found = {}, {}, [], set(), []

    def visit(v):
        index[v] = low[v] = len(index)
        stack.append(v)
        on.add(v)
        for w in graph.get(v, ()):
            if w not in index:
                visit(w)
                low[v] = min(low[v], low[w])
            elif w in on:
                low[v] = min(low[v], index[w])
        if low[v] == index[v]:
            group = []
            while True:
                w = stack.pop()
                on.discard(w)
                group.append(w)
                if w == v:
                    break
            if len(group) > 1:
                found.append(sorted(group))

    for v in sorted(graph):
        if v not in index:
            visit(v)
    return found


def modules(crate, sources):
    """Estimated edges between the top-level modules of a crate, from paths such as `session::Store`."""
    prefix = f"crates/{crate}/src/"
    owner = {}
    for path in sources:
        if path.startswith(prefix):
            first = path[len(prefix) :].split("/")[0]
            owner[path] = first.removesuffix(".rs")
    names = set(owner.values()) - {"lib", "main", "bin"}
    edges = collections.Counter()
    for path, module in owner.items():
        for line in sources[path]:
            if line.lstrip().startswith("//"):
                continue
            for used in re.findall(r"(?<![\w:])(?:crate::|super::)*(\w+)::", line):
                if used in names and used != module:
                    edges[(module, used)] += 1
    graph = collections.defaultdict(set)
    for a, b in edges:
        graph[a].add(b)
    return {
        "modules": len(names),
        "edges": [
            {"from": a, "to": b, "uses": n} for (a, b), n in sorted(edges.items())
        ],
        "cycles": components(graph),
    }


def crates(root):
    data = json.loads(
        run(
            root,
            "cargo",
            "metadata",
            "--locked",
            "--offline",
            "--no-deps",
            "--format-version",
            "1",
        )
    )
    names = {p["name"] for p in data["packages"]}
    edges = {"normal": [], "dev": [], "build": []}
    for package in data["packages"]:
        for dep in package["dependencies"]:
            if dep["name"] in names:
                optional = {"optional": True} if dep["optional"] else {}
                edges[dep["kind"] or "normal"].append(
                    {"from": package["name"], "to": dep["name"], **optional}
                )
    return edges


def summary(report, stream):
    """Short CI view. Keep the full measurements in the JSON report."""
    print("### Rust complexity at `" + report["commit"][:12] + "`", file=stream)
    print("Clippy estimates for review. No additional thresholds.\n", file=stream)
    print("| Function | Lines | Cognitive complexity |", file=stream)
    print("|---|---:|---:|", file=stream)
    for row in sorted(report["functions"], key=lambda r: -r["complexity"])[:10]:
        print(
            f" | `{row['file']}:{row['line']} {row['function']}` |"
            f" {row['lines']} | {row['complexity']} |",
            file=stream,
        )
    print("\n| Estimated graph | Modules | Edges | Largest cycle |", file=stream)
    print("|---|---:|---:|---:|", file=stream)
    for crate, graph in report["modules"].items():
        largest = max(map(len, graph["cycles"]), default=0)
        print(
            f"| {crate} | {graph['modules']} | {len(graph['edges'])} | {largest} |",
            file=stream,
        )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("checkout", type=pathlib.Path)
    parser.add_argument("--coverage", type=pathlib.Path)
    parser.add_argument("--summary", type=pathlib.Path, help="append a Markdown overview")
    args = parser.parse_args()
    root = args.checkout.resolve()
    sys.path.insert(0, str(pathlib.Path(__file__).parent))
    from h00_scope import kind, without_tests

    tracked = run(root, "git", "ls-files", "crates").split()
    sources = {
        p: without_tests((root / p).read_text())
        for p in tracked
        if p.endswith(".rs") and kind(p) == "production"
    }
    raw = {p: (root / p).read_text().split("\n") for p in sources}
    found = functions(root, raw)
    visible = {p for p in sources}
    found = [
        f for f in found if f["file"] in visible and sources[f["file"]][f["line"] - 1]
    ]
    churn = collections.Counter(
        line
        for line in run(
            root, "git", "log", "--format=", "--name-only", "--", "crates"
        ).splitlines()
        if line
    )
    covered = {}
    if args.coverage:
        for item in json.loads(args.coverage.read_text())["data"][0]["files"]:
            name = item["filename"].split("/crates/")[-1]
            covered["crates/" + name] = round(item["summary"]["lines"]["percent"], 1)
    files = []
    for path, lines in sources.items():
        mine = [f for f in found if f["file"] == path]
        body = "\n".join(lines)
        files.append(
            {
                "file": path,
                "physical": len(raw[path]) - 1,
                "code": sum(
                    bool(x.strip()) and not x.lstrip().startswith("//") for x in lines
                ),
                "functions": len(mine),
                "longest": max((f["lines"] for f in mine), default=0),
                "complexity_max": max((f["complexity"] for f in mine), default=0),
                "public": len(
                    re.findall(
                        r"^\s*pub (?:async |unsafe |const )*(?:fn|struct|enum|trait|type|const|static|mod)\b",
                        body,
                        re.MULTILINE,
                    )
                ),
                "commits": churn[path],
                "line_coverage": covered.get(path),
            }
        )
    report = {
        "commit": run(root, "git", "rev-parse", "HEAD").strip(),
        "measured": [
            "functions.lines",
            "functions.complexity",
            "functions.deep_blocks",
            "line_coverage",
        ],
        "estimated": ["modules", "public", "functions.end"],
        "nesting_threshold": NESTING,
        "features": FEATURES,
        "crates": crates(root),
        "modules": {c: modules(c, sources) for c in GRAPHED},
        "files": files,
        "functions": found,
    }
    if args.summary:
        with args.summary.open("a") as stream:
            summary(report, stream)
    json.dump(report, sys.stdout, indent=1)
    print()


if __name__ == "__main__":
    main()
