"""Small synthetic spec-parity check. Run each depth on a fresh loopback server."""
import argparse
import hashlib
import json
from pathlib import Path
import sys
import urllib.request

sys.path.insert(0, str(Path(__file__).resolve().parent))
from toolcalls import ask, form


def obj(**props):
    return {"type": "object", "properties": props, "required": list(props),
            "additionalProperties": False}


def array(item):
    return {"type": "array", "items": item}


def tool(name, schema):
    return {"type": "function", "function": {"name": name, "parameters": schema}}


STRING = {"type": "string"}
INT = {"type": "integer"}
TOOLS = [
    tool("read_files", obj(paths=array(STRING))),
    tool("queue_tests", obj(suites=array(obj(name=STRING, cases=array(INT))),
                            options=obj(retries=INT, verbose={"type": "boolean"}))),
]
TARGET = [
    ("read_files", {"paths": ["src/cache.rs", "tests/cache.rs"]}),
    ("queue_tests", {"suites": [{"name": "cache", "cases": [3, 5, 8]},
                                {"name": "lexer", "cases": [2]}],
                     "options": {"retries": 1, "verbose": False}}),
]


def canonical(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))


def digest(value):
    return hashlib.sha256(canonical(value).encode()).hexdigest()


def case(url, seed, stream):
    body = {
        "model": "amd-engine", "messages": [{"role": "user", "content": (
            "Make exactly two independent tool calls in this response in the following order. "
            "First read src/cache.rs and tests/cache.rs together. Then queue tests for the cache "
            "suite (cases 3, 5, 8) and the lexer suite (case 2), with retries 1 and verbose false. "
            "Do not wait for results between calls. Do not write prose."
        )}], "tools": TOOLS, "tool_choice": "auto", "parallel_tool_calls": True,
        "max_tokens": 384, "chat_template_kwargs": {"enable_thinking": False},
        "temperature": 0.0 if seed == 0 else 0.7, "seed": seed, "cache_prompt": False,
    }
    message, finish, usage, timings, wall = ask(url, body, stream)
    calls, errors = form(TOOLS, message.get("tool_calls") or [])
    duplicates = len(calls) - len(set(map(canonical, calls)))
    ok = (not errors and finish == "tool_calls" and not duplicates
          and canonical(calls) == canonical(TARGET))
    return dict(seed=seed, stream=stream, request=digest(body), calls=calls, errors=errors,
                duplicates=duplicates, finish=finish, ok=ok, usage=usage, timings=timings,
                wall_s=wall, answer=digest([calls, message.get("content") or "", finish]))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--spec", type=int, choices=[0, 1, 2], required=True)
    parser.add_argument("--reference", type=Path)
    args = parser.parse_args()
    if args.spec and not args.reference:
        parser.error("Pass the --spec 0 output as --reference")
    url = f"http://127.0.0.1:{args.port}"
    with urllib.request.urlopen(url + "/v1/models", timeout=10) as r:
        engine = json.load(r)["data"][0]["meta"]["engine"]
    if engine["spec_depth"] != args.spec:
        raise ValueError("unexpected speculation depth")
    ref = {}
    if args.reference:
        for line in args.reference.read_text().splitlines():
            row = json.loads(line)
            if row["spec"] != 0:
                raise ValueError("reference depth must be zero")
            ref[row["seed"], row["stream"]] = row
    passed = True
    with args.out.open("x") as out:
        for seed in range(6):
            plain = None
            for stream in (False, True):
                row = case(url, seed, stream)
                row["spec"] = args.spec
                if not stream:
                    plain = row["answer"]
                row["stream_match"] = plain == row["answer"]
                if args.reference:
                    base = ref[seed, stream]
                    if base["request"] != row["request"]:
                        raise ValueError("unmatched prompt or seed")
                    row["spec_match"] = base["answer"] == row["answer"]
                passed &= row["ok"] and row["stream_match"] and row.get("spec_match", True)
                print(canonical(row), file=out, flush=True)
                print(seed, stream, row["ok"], row["stream_match"], row.get("spec_match"),
                      round(row["wall_s"], 3), flush=True)
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
