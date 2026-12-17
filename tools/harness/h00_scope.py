#!/usr/bin/env python3
"""Scope inventory of one commit for todo/2026-12-16-h00.md, step 02 (T and Q test matrices).

Reads the tracked files of a commit, never the working tree, so states A, B and C are compared with
the same tool:

  python3 -B tools/harness/h00_scope.py COMMIT [REPOSITORY] >scope.json

Every file gets an area and a kind. Production Rust, Python and shell files also list the places that
start processes, use the network, write files, read environment switches, start threads or contain
unsafe code. These are text matches with `#[cfg(test)]` modules removed. They show where to look.
They do not prove that a path runs or that nothing was missed.
"""

import collections
import json
import pathlib
import re
import subprocess
import sys

RUST = {
    "process": r"Command::new\(|\bpre_exec\(|libc::(?:fork|kill|execv\w*)\b",
    "network": r"\b(?:TcpStream|TcpListener|UnixStream|UnixListener|ToSocketAddrs)\b|\bureq::|hyper_util::",
    "write": r"fs::(?:write|create_dir\w*|rename|remove_\w+|copy|hard_link|set_permissions)\b"
    r"|File::(?:create|options)|OpenOptions|Connection::open|libc::(?:rename\w*|unlink\w*|mkdtemp|symlink)",
    "environment": r"env::(?:var|var_os|vars|set_var|remove_var)\b",
    "thread": r"thread::(?:spawn|Builder|scope)|tokio::spawn|spawn_blocking|spawn_local",
    "unsafe": r"\bunsafe\b",
}
SCRIPT = {
    "process": r"subprocess\.|os\.(?:system|exec\w+|fork)|pty\.",
    "network": r"\bcurl\b|\bwget\b|urllib|http\.client|socket\.|\bssh\b|\brsync\b|huggingface|git (?:clone|push|fetch)",
    "write": r"\.write_(?:text|bytes)\(|open\([^)]*['\"][wax]b?['\"]|shutil\.|os\.(?:remove|rename|unlink|replace)"
    r"|\brm -|\bmkdir\b|\bmktemp\b|\bcp\b ",
    "privileged": r"\bsudo\b|systemctl|/sys/class|/etc/",
}


def git(repo, *args):
    return subprocess.run(
        ["git", "-C", repo, *args], check=True, capture_output=True
    ).stdout


def kind(path):
    parts = path.split("/")
    name = parts[-1]
    if path.startswith("bench/results/"):
        return "evidence"
    if parts[0] == "spike":
        return "prototype"
    if path in (
        "crates/tokenizer/src/unicode_data.rs",
        "data/draft_vocab.u32",
        "Cargo.lock",
    ):
        return "generated"
    if parts[0] == "crates":
        if "tests" in parts[2:-1] or name == "tests.rs" or name.endswith("_tests.rs"):
            return "test"
        if "examples" in parts[2:-1]:
            return "example"
        return (
            "production" if name.endswith((".rs", ".toml", ".py", ".txt")) else "data"
        )
    if parts[0] == "kernels":
        return "production" if name.endswith((".comp", ".glsl")) else "document"
    if name.endswith((".md", ".pdf", ".svg")):
        return "document"
    if parts[0] == "tools" or name.endswith(".sh"):
        return "test" if name.startswith("test_") or "tests" in parts else "tool"
    if parts[0] == ".github":
        return "ci"
    return "data"


def area(path):
    parts = path.split("/")
    if parts[0] in ("crates", "tools") and len(parts) > 2:
        return "/".join(parts[:2])
    return parts[0] if len(parts) > 1 else "(root)"


def without_tests(text):
    """Blank inline `#[cfg(test)]` items. rustfmt ends a top-level item with a brace in column one."""
    out, skip, armed = [], False, False
    for line in text.split("\n"):
        if line.startswith(("#[cfg(test)]", "#[test]", "#[tokio::test")):
            armed = True
        if (
            armed
            and not skip
            and line.endswith("{")
            and not line.startswith((" ", "#"))
        ):
            skip = True
        hidden = armed or skip
        if skip and line.startswith("}"):
            skip = armed = False
        elif armed and not skip and line.endswith(";") and not line.startswith(" "):
            armed = False
        out.append("" if hidden else line)
    return out


def effects(path, text):
    rules, lines = (
        (RUST, without_tests(text))
        if path.endswith(".rs")
        else (SCRIPT, text.split("\n"))
    )
    found = {}
    for name, rule in rules.items():
        hits = [
            [number, line.strip()[:140]]
            for number, line in enumerate(lines, 1)
            if re.search(rule, line) and not line.lstrip().startswith(("//", "#", "*"))
        ]
        if hits:
            found[name] = hits
    return found


def main():
    commit = sys.argv[1]
    repo = sys.argv[2] if len(sys.argv) > 2 else "."
    sha = git(repo, "rev-parse", f"{commit}^{{commit}}").decode().strip()
    names = (
        git(repo, "ls-tree", "-r", "-z", "--name-only", sha).decode().split("\0")[:-1]
    )
    # One process for all blobs: about 2,000 files outside the evidence directories.
    wanted = [n for n in names if kind(n) != "evidence"]
    ask = "".join(f"{sha}:{n}\n" for n in wanted).encode()
    raw = subprocess.run(
        ["git", "-C", repo, "cat-file", "--batch"],
        input=ask,
        check=True,
        capture_output=True,
    ).stdout
    files, at = [], 0
    for name in wanted:
        end = raw.index(b"\n", at)
        size = int(raw[at:end].split()[-1])
        blob = raw[end + 1 : end + 1 + size]
        at = end + size + 2
        row = {"path": name, "area": area(name), "kind": kind(name), "bytes": size}
        if b"\0" not in blob[:8192]:
            row["lines"] = blob.count(b"\n")
            if row["kind"] in ("production", "tool", "ci") and pathlib.PurePath(
                name
            ).suffix in (".rs", ".py", ".sh", ".yml"):
                row["effects"] = effects(name, blob.decode("utf-8", "replace"))
        files.append(row)
    areas = collections.defaultdict(lambda: collections.defaultdict(lambda: [0, 0]))
    for row in files:
        cell = areas[row["area"]][row["kind"]]
        cell[0] += 1
        cell[1] += row.get("lines", 0)
    report = {
        "commit": sha,
        "estimated": "effects are text matches outside test modules",
        "evidence_files": len(names) - len(wanted),
        "areas": {
            a: {k: {"files": v[0], "lines": v[1]} for k, v in sorted(c.items())}
            for a, c in sorted(areas.items())
        },
        "files": files,
    }
    json.dump(report, sys.stdout, ensure_ascii=False, indent=1)
    print()


if __name__ == "__main__":
    main()
