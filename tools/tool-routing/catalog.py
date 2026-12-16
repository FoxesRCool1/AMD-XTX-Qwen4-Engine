"""Build catalog.json from the reviewed table. `--check` fails if the file is out of date."""

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2] / "configs/tool-routing"
EFFECTS = {"r": "read", "w": "write", "x": "execute", "n": "network", "c": "configure"}
TYPES = {"str": "string", "int": "integer", "num": "number", "bool": "boolean"}


def parameters(text):
    props, required = {}, []
    for item in text.split():
        name, kind = item.split(":", 1)
        if name.endswith("?"):
            name = name[:-1]
        else:
            required.append(name)
        if kind == "list":
            props[name] = {"type": "array", "items": {"type": "string"}}
        elif kind in TYPES:
            props[name] = {"type": TYPES[kind]}
        else:
            props[name] = {"type": "string", "enum": kind.split("/")}
    return {"type": "object", "properties": props, "required": required,
            "additionalProperties": False}


def build():
    servers = {}
    for line in (ROOT / "catalog.txt").read_text().splitlines():
        if not line or line.startswith("#"):
            continue
        source, name, effects, params, text, words, german, english = line.split("|")
        servers.setdefault(source, []).append({
            "name": name, "description": text, "parameters": parameters(params),
            "effects": [EFFECTS[e] for e in effects], "synonyms": words.split(),
            "intents": [german, english], "group": source,
            "idempotent": effects.strip("n") == "r"})
    results = json.loads((ROOT / "results.json").read_text())
    return {"version": 1, "servers": [
        {"name": s, "tools": tools, "results": results.get(s, {})} for s, tools in servers.items()]}


def main():
    text = json.dumps(build(), ensure_ascii=False, indent=1) + "\n"
    path = ROOT / "catalog.json"
    if "--check" in sys.argv:
        if path.read_text() != text:
            raise SystemExit("catalog.json is out of date, run tools/tool-routing/catalog.py")
    else:
        path.write_text(text)
        tools = sum(len(s["tools"]) for s in json.loads(text)["servers"])
        print(tools, "tools from", len(json.loads(text)["servers"]), "sources")


if __name__ == "__main__":
    main()
