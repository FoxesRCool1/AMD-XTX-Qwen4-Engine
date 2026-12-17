#!/usr/bin/env python3
"""Repeated code of one build state for todo/2026-12-16-h00.md (Q01, Q04).

  python3 -B tools/harness/h00_duplicates.py CHECKOUT >duplicates.json

Compares token sequences, not lines, so layout and comments do not matter. `exact` keeps names and
values, `similar` replaces both, which finds copies that were renamed. Groups are candidates: code that
looks alike can follow different rules, and an independent reference must stay independent.
Rust test modules are left out. Shaders, Rust and Python are never compared with each other.
"""

import collections
import json
import pathlib
import re
import subprocess
import sys

TOKEN = re.compile(
    r"(?P<comment>//[^\n]*|/\*.*?\*/|\#(?!\[|!|include|define|if|el|end|extension|version)[^\n]*)"
    r'|(?P<text>""".*?"""|"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\\n])\')'
    r"|(?P<number>\b\d[\w.]*)|(?P<word>[A-Za-z_]\w*)|(?P<sign>[^\s\w])",
    re.DOTALL,
)
WORDS = (
    "fn let mut if else match for while loop return break continue impl struct enum pub use mod async await move ref "
    "const static type where in as self Self true false None Some Ok Err def class import from with try except raise "
    "yield lambda not and or is pass void float int uint uvec2 uvec3 uvec4 vec2 vec4 layout uniform buffer shared"
)
KEEP = set(WORDS.split())
# Shortest reported run of tokens. 60 tokens are roughly six to ten lines of Rust.
LIMIT = {"exact": 60, "similar": 110}


def tokens(text, similar):
    out = []
    line, at = 1, 0
    for m in TOKEN.finditer(text):
        line += text.count("\n", at, m.start())
        at = m.start()
        if m["comment"]:
            continue
        value = m[0]
        if similar:
            if m["text"]:
                value = "S"
            elif m["number"]:
                value = "0"
            elif m["word"] and value not in KEEP:
                value = "n"
        out.append((value, line))
    return out


def clones(files, similar):
    """Groups of maximal equal token runs with at least LIMIT tokens."""
    size = LIMIT["similar" if similar else "exact"]
    streams = {p: tokens(t, similar) for p, t in files.items()}
    places = collections.defaultdict(list)
    for path, stream in streams.items():
        values = [v for v, _ in stream]
        for i in range(len(values) - size + 1):
            places[hash(tuple(values[i : i + size]))].append((path, i))
    pairs = set()
    for spots in places.values():
        if 1 < len(spots) <= 40:
            first = spots[0]
            for other in spots[1:]:
                pairs.add((first, other))
    groups = {}
    for (pa, a), (pb, b) in pairs:
        if ((pa, a - 1), (pb, b - 1)) in pairs:
            continue  # starts earlier, reported there
        sa, sb, n = streams[pa], streams[pb], 0
        while a + n < len(sa) and b + n < len(sb) and sa[a + n][0] == sb[b + n][0]:
            if pa == pb and a + n >= b:
                break  # a table or a repeated statement overlapping itself
            n += 1
        if n < size:
            continue
        key = (pa, sa[a][1], n)
        group = groups.setdefault(
            key, {"tokens": n, "places": {f"{pa}:{sa[a][1]}-{sa[a + n - 1][1]}"}}
        )
        group["places"].add(f"{pb}:{sb[b][1]}-{sb[b + n - 1][1]}")
    result = [
        {"tokens": g["tokens"], "places": sorted(g["places"])}
        for g in groups.values()
        if len(g["places"]) > 1
    ]
    result.sort(key=lambda g: (-g["tokens"], g["places"]))
    return outermost(result)


def outermost(groups):
    """Drops a run whose every place lies inside one place of a longer run."""
    kept, spans = [], []
    for group in groups:
        mine = []
        for place in group["places"]:
            path, lines = place.rsplit(":", 1)
            start, end = map(int, lines.split("-"))
            mine.append((path, start, end))
        if any(
            all(
                any(p == q and a >= b and c <= d for q, b, d in big) for p, a, c in mine
            )
            for big in spans
        ):
            continue
        kept.append(group)
        spans.append(mine)
    kept.sort(key=lambda g: (-g["tokens"] * (len(g["places"]) - 1), g["places"]))
    return kept


def main():
    root = pathlib.Path(sys.argv[1]).resolve()
    sys.path.insert(0, str(pathlib.Path(__file__).parent))
    from h00_scope import kind, without_tests

    listed = subprocess.run(
        ["git", "ls-files"], cwd=root, check=True, capture_output=True, text=True
    ).stdout.split("\n")
    wanted = {"rust": (".rs",), "shader": (".comp", ".glsl"), "python": (".py",)}
    report = {
        "commit": subprocess.run(
            ["git", "rev-parse", "HEAD"],
            cwd=root,
            check=True,
            capture_output=True,
            text=True,
        ).stdout.strip(),
        "limit_tokens": LIMIT,
    }
    for language, ends in wanted.items():
        files = {}
        for path in listed:
            if path.endswith(ends) and kind(path) in ("production", "tool"):
                text = (root / path).read_text()
                files[path] = (
                    "\n".join(without_tests(text)) if language == "rust" else text
                )
        exact, similar = clones(files, False), clones(files, True)
        report[language] = {"files": len(files), "exact": exact, "similar": similar}
    json.dump(report, sys.stdout, indent=1)
    print()


if __name__ == "__main__":
    main()
