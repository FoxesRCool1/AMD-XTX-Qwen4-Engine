"""MA01. Reconcile the frozen step 03 scan with B, then include fixtures and tools.

Run at the repository root. Each output row represents one rule per source line.
Only record markers, never prompt contents, training rows or environment values.
"""

import collections
import csv
import gzip
import io
import json
import re
import subprocess
import sys
from pathlib import Path

from h00_model import BACKEND, RULES
from h00_scope import area, git, kind, without_tests

MORE = {
    "token id": r"\b(?:24[78]_?\d{3}|(?:bos|eos|eot|pad)_token_id)\b",
    "model alias": r'"model"\s*:\s*"amd-engine"',
    "role mapping": r"""["']role["']\s*:\s*["'](?:assistant|tool|system|user|developer)["']""",
    "template": r"(?i)chat_template|apply-template|template_sha256|enable_thinking",
    "stop": r"""(?i)stop_(?:token|sequence|word)|["']stop["']|\[DONE\]""",
    "parser": r"(?i)serde_json::from_|json\.loads?\(|xml(?:\.|::)|<tool_call|reasoning_content",
    "tool bound": r"(?i)too many calls|tool[-_](?:k|limit|budget)|max_tool|limits\.k\b",
    "byte estimate": r"(?i)bytes.per.token|div_ceil\(4\)|len\(.+?\)\s*//\s*4",
    "layer count": r"(?i)\b(?:n_layers?|layers?|blocks?|trunk)\b.{0,25}\b(?:30|40|41)\b|\b0\.\.40\b",
    "window": r"(?i)\b(?:128|256)k\b|\b(?:32_?768|16_?384)\b|\bMAX_OUTPUT\b",
    "quantization": r"(?i)\b(?:[iu]?q[48](?:_\w+)?|kv_q8|q8_0)\b",
    "hardware": r"(?i)\b(?:R9700|gfx\d+|radeon|vulkan|nvidia|cuda)\b",
}
PATTERNS = {name: re.compile(pattern) for name, pattern in (RULES | MORE).items()}
SYMBOL = re.compile(
    r"^\s*(?:(?:pub(?:\(\w+\))?|async|unsafe|static|inline)\s+)*"
    r"(?:fn|def|class|const|struct|enum|void|bool|float|uint)\s+(\w+)"
)
PATHS = ("crates", "kernels", "tools", "configs", "bench/workloads", "data")
EXT = {
    ".rs",
    ".toml",
    ".py",
    ".sh",
    ".json",
    ".jsonl",
    ".tsv",
    ".txt",
    ".comp",
    ".glsl",
    ".cpp",
    ".hip",
    ".u32",
    ".jinja",
    ".jinja2",
    ".yaml",
    ".yml",
}
CALLER = {
    "backend": "Job::request / fit",
    "context": "Job::request",
    "control": "Chat::execute / Proposals",
    "runtime": "Job::drive / run",
    "invocation": "cli",
    "media": "attach / Job::drive",
    "ui": "ui::run",
    "history": "Chat::execute",
    "route": "Router::refresh / Job::drive",
    "skills": "Chat::execute",
    "live": "live::execute / Job::side",
    "replay": "Target::connect",
    "wire": "complete_turn",
    "experiments": "Job::drive / draft",
    "mcp": "specs / Policy",
    "budget": "parse / Engine::plan",
    "lib": "main",
    "help": "main",
}


def files(ref):
    if ref == "worktree":
        paths = git(".", "ls-files", "-co", "--exclude-standard", "--", *PATHS)
    else:
        paths = git(".", "ls-tree", "-r", "--name-only", ref, "--", *PATHS)
    names = sorted(
        n
        for n in paths.decode().splitlines()
        if Path(n).suffix in EXT and n != "crates/tokenizer/src/unicode_data.rs"
    )
    if ref == "worktree":
        for name in names:
            yield name, Path(name).read_bytes()
        return
    query = "".join(f"{ref}:{n}\n" for n in names)
    data = io.BytesIO(
        subprocess.run(
            ["git", "cat-file", "--batch"],
            input=query.encode(),
            capture_output=True,
            check=True,
        ).stdout
    )
    for name in names:
        size = int(data.readline().split()[-1])
        yield name, data.read(size)
        assert data.read(1) == b"\n"


def decision(path, test, rule):
    """Class, consumer, replacement, regression target and migration status."""
    owner = area(path)
    if (
        test
        or kind(path) in ("test", "example")
        or path.endswith(("/parity.rs", "/contracts.rs"))
    ):
        return (
            "product",
            "fixture runner",
            "pin fixture profile",
            "MA12",
            "keep isolated",
        )
    if owner in BACKEND or owner == "crates/gguf" or path == "data/draft_vocab.u32":
        return (
            "backend",
            "native worker / build",
            "local implementation",
            "engine parity",
            "keep",
        )
    if owner in ("crates/template", "crates/tokenizer") or path.startswith(
        "crates/server/src/text"
    ):
        return (
            "adapter",
            "server prepare / decode",
            "profile codec",
            "golden / M01-05",
            "server owned",
        )
    if owner == "crates/server":
        if rule in (
            "template",
            "role mapping",
            "role or stop marker",
            "thinking or tool tag",
            "stop",
        ):
            return (
                "adapter",
                "HTTP routes",
                "profile codec",
                "golden / M01-05",
                "server owned",
            )
        return (
            "backend",
            "server startup / API",
            "inspect profile",
            "server tests",
            "keep",
        )
    if owner == "crates/decision" or owner == "crates/routing":
        return "adapter", "routing / shadow", "digest-bound profile", "MA09", "24"
    if owner == "crates/cli":
        return "product", "main", "explicit local profile", "test_cli.py", "26"
    if owner != "crates/agent":
        if (
            owner in ("tools/decision", "tools/tool-routing", "configs")
            or "train" in path
        ):
            return (
                "product",
                "training / evaluation",
                "tag corpus by profile",
                "MA09",
                "24",
            )
        return (
            "product",
            "benchmark / tool",
            "select named fixture",
            "MA12",
            "keep isolated",
        )
    module = path.split("/")[3].split(".")[0]
    via = CALLER.get(module, "agent::cli")
    if path.endswith("/backend/transport.rs") or module == "inference":
        return (
            "backend",
            "Session::start / inspect",
            "typed response",
            "backend::contracts",
            "17",
        )
    if module in ("live", "mcp") and rule == "stop":
        return "product", via, "host stop command", "test_cli.py", "keep"
    if path.endswith("/experiments/shadow.rs") and rule == "template":
        return "core defect", via, "routing identity", "MA09", "24"
    if module in ("backend", "wire"):
        return (
            "adapter",
            via,
            "EngineChat codec / prefix",
            "backend:: / golden",
            "18,22",
        )
    if module == "replay":
        return "backend", via, "script capacity", "replay::tests", "17"
    if rule == "model alias":
        return "core defect", via, "bound identity", "M01-05", "18,23"
    if rule == "byte estimate":
        return "core defect", via, "profile count", "M17-20", "20"
    if rule in ("role mapping", "template", "stop", "thinking or tool tag"):
        return "adapter", via, "canonical messages", "golden / M09-16", "18,22,23"
    if rule == "parser":
        return "product", via, "retain host validation", "test_cli.py", "review 23"
    if module in ("route", "experiments") and rule in (
        "recurrent or draft state",
        "model name",
    ):
        return "core defect", via, "routing identity", "MA09", "24"
    if module == "media" or rule == "model name":
        return "core defect", via, "capability snapshot", "M06-08", "19,23"
    if module == "mcp" or module == "experiments" and rule == "context size":
        return "product", via, "byte guard", "test_cli.py", "keep"
    if rule in ("context size", "window", "tool bound"):
        return "product", via, "intersect policy and profile", "M17-20", "20"
    return "product", via, "capability-gated telemetry / flags", "M06-08", "19,23"


def scan(ref):
    for path, blob in files(ref):
        if path == "data/draft_vocab.u32":
            yield (
                path,
                0,
                "draft_vocab",
                "token id",
                "u32 table",
                *decision(path, False, "token id"),
            )
            continue
        text = blob.decode(errors="replace")
        visible = without_tests(text) if path.endswith(".rs") else None
        symbol = Path(path).stem
        for line, raw in enumerate(text.split("\n"), 1):
            if found := SYMBOL.match(raw):
                symbol = found[1]
            if not raw.strip() or raw.lstrip().startswith(("//", "# ")):
                continue
            test = visible is not None and not visible[line - 1]
            for rule, pattern in PATTERNS.items():
                if match := pattern.search(raw):
                    yield (
                        path,
                        line,
                        symbol,
                        rule,
                        match[0][:48],
                        *decision(path, test, rule),
                    )


def main(out):
    out.mkdir(exist_ok=True, parents=True)
    history = Path("bench/results/H00-20261216")
    references = {
        "A": json.loads((history / "model-a.json").read_text()),
        "phase3": json.loads((history / "phase3/model-b.json").read_text()),
    }
    summary = {}
    table = io.StringIO()
    writer = csv.writer(table, delimiter="\t", lineterminator="\n")
    writer.writerow(
        [
            "state",
            "path",
            "line",
            "symbol",
            "assumption",
            "marker",
            "class",
            "caller",
            "replacement",
            "test",
            "migration",
        ]
    )
    for name, ref in [
        ("A", "h00-a"),
        ("phase3", references["phase3"]["commit"]),
        ("RC2", "h00-b-rc2"),
        ("B", "1b51f07"),
        ("17", "worktree"),
    ]:
        revision = (
            ref
            if ref == "worktree"
            else git(".", "rev-parse", ref + "^{commit}").decode().strip()
        )
        rows = list(scan(ref))
        if name in references:
            reference = references[name]
            assert revision == reference["commit"]
            found = {(f"{r[0]}:{r[1]}", r[3]) for r in rows}
            missing = [
                (p["place"], p["rule"])
                for p in reference["places"]
                if (p["place"], p["rule"]) not in found
            ]
            assert not missing, missing
        for row in rows:
            writer.writerow((name, *row))
        summary[name] = {
            "revision": revision,
            "rows": len(rows),
            "classes": collections.Counter(r[5] for r in rows),
            "agent": collections.Counter(
                r[5] for r in rows if area(r[0]) == "crates/agent"
            ),
        }
    (out / "inventory.tsv.gz").write_bytes(
        gzip.compress(table.getvalue().encode(), mtime=0)
    )
    (out / "inventory.json").write_text(
        json.dumps(summary, indent=2, sort_keys=True) + "\n"
    )


if __name__ == "__main__":
    main(Path(sys.argv[1]))
