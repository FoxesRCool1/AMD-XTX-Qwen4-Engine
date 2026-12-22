"""Render the documentation examples from successful SDK response captures."""

import argparse
import json
from pathlib import Path

from audit import audit
from report import read_lines
from wire import require

DOC = Path(__file__).resolve().parents[2] / "docs/api-compatibility.md"
BEGIN = "<!-- api-example-begin -->"
END = "<!-- api-example-end -->"


def excerpt(raw, chat):
    value = json.loads(raw)
    value["id"] = "chatcmpl-example" if chat else "msg_example"
    if chat:
        value.pop("timings")
        value["created"] = 0
    if "crimson" in value:
        value["crimson"]["request_id"] = "req-example"
    return json.dumps(value, ensure_ascii=False, indent=2)


def examples(out):
    blocks = []
    for api, title in [("chat", "Chat Completions"), ("messages", "Messages")]:
        rows = read_lines(out / f"python-{api}.jsonl")
        for name, caption in [
            ("plain", "default"),
            ("thinking", "with diagnostics and thinking"),
        ]:
            key = f"{api}/json/{name}"
            (row,) = [r for r in rows if r["id"] == key]
            require(row["status"] == 200, key)
            blocks.append(
                f"### {title} {caption}\n\n"
                + chr(96) * 3
                + "json\n"
                + excerpt(row["raw"], api == "chat")
                + "\n"
                + chr(96) * 3
            )
    return "\n\n".join(blocks)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    audit(args.directory)
    data = examples(args.directory)
    current = DOC.read_text()
    before, rest = current.split(BEGIN)
    _, after = rest.split(END)
    updated = before + BEGIN + "\n\n" + data + "\n\n" + END + after
    if args.check:
        require(updated == current, "stale API examples")
    else:
        DOC.write_text(updated)


if __name__ == "__main__":
    main()
