#!/usr/bin/env python3
"""Propose one whole-file edit via a loopback Crimson server. Never modify inputs."""
import argparse
import difflib
import http.client
import json
from io import StringIO
from pathlib import Path
import sys

END = "<END_OF_FILE>"
LIMIT = 1024 * 1024


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def validate(text):
    check(isinstance(text, str) and text.endswith("\n"), "expected nonempty LF-terminated text")
    check(len(text.encode("utf-8")) <= LIMIT, "file too large")
    check(not text.startswith("\ufeff"), "UTF-8 BOM is unsupported")
    check(END not in text, "reserved marker in file")
    check(not any((ord(c) < 32 and c not in '\n\t') or ord(c) == 127 for c in text),
          "unsupported control character or non-LF line ending")


def request(source, instruction, max_tokens=4096):
    validate(source)
    check(instruction.strip() and END not in instruction, "empty task or marker collision")
    check(0 < max_tokens <= 16384, "invalid response limit")
    rules = (
        "Return the entire edited file as raw source, no fences or explanation. "
        "Preserve every unrelated byte, including comments, indentation and blank lines. "
        "When renaming identifiers, leave quoted text unchanged unless explicitly requested. "
        "If asked to change a starting value, edit the initializer. "
        "Use LF and keep the final newline. "
        f"Immediately after the final LF, write {END} on its own line. "
        "Do not write anything after that marker."
    )
    return dict(model="amd-engine", stream=False, cache_prompt=False, seed=1,
                continue_final_message="content", add_generation_prompt=False,
                temperature=0.0, presence_penalty=0.0, top_p=0.95, top_k=20,
                max_tokens=max_tokens, messages=[
                    dict(role="user", content=f"{instruction}\n{rules}\n\n{source}"),
                    dict(role="assistant", content="")])


def extract(response):
    choices = response["choices"]
    check(len(choices) == 1, "expected a single completion")
    choice = choices[0]
    check(choice["finish_reason"] == "stop", "incomplete completion")
    msg = choice["message"]
    check(msg.get("role") == "assistant" and not msg.get("tool_calls")
          and not msg.get("function_call") and not msg.get("refusal"), "unexpected response type")
    raw = msg["content"]
    check(isinstance(raw, str) and raw.endswith(END), "missing or trailing data after marker")
    candidate = raw[:-len(END)]
    validate(candidate)
    check(not candidate.lstrip().startswith(("~~~", chr(96)*3)), "unexpected code fence")
    return candidate


def contract(source, replacements):
    """Compile simultaneous replacements on the original, without making a request."""
    spans = []
    for before, after in replacements:
        i = source.find(before)
        check(before and i >= 0 and source.find(before, i+1) == -1, "non-unique replacement")
        spans.append((i, i+len(before), after))
    if spans:
        pos, parts = 0, []
        for i, j, new in sorted(spans):
            check(i >= pos, "overlapping replacements")
            parts.extend((source[pos:i], new))
            pos = j
        parts.append(source[pos:])
        return "".join(parts)
    return None


def lf_lines(text):
    """Match LF line numbering in both scope checks and the unified diff."""
    return StringIO(text, newline="\n").readlines()


def review(source, candidate, *, replacements=(), require=(), protect=(), lines=None):
    """Apply constraints to the response only. Never include these in the model input."""
    validate(source)
    validate(candidate)
    check(candidate != source, "unchanged response")
    if lines is not None:
        first, last = lines
        old = lf_lines(source)
        check(1 <= first <= last <= len(old), "invalid editable line range")
        left, right = "".join(old[:first-1]), "".join(old[last:])
        check(len(candidate) >= len(left)+len(right) and candidate.startswith(left)
              and candidate.endswith(right), "change outside editable lines")
        middle = candidate[len(left):len(candidate)-len(right)]
        check(not middle or middle.endswith("\n"), "merged a protected line")
    for literal in protect:
        check(literal and source.count(literal) > 0
              and source.count(literal) == candidate.count(literal), "protected count changed")
    for literal in require:
        check(literal and literal in candidate, "required text absent")
    expected = contract(source, replacements)
    check(expected is None or expected == candidate, "unexpected edits")
    return candidate


def complete(body, port):
    client = http.client.HTTPConnection("127.0.0.1", port, timeout=240)
    try:
        client.request("POST", "/v1/chat/completions", json.dumps(body),
                       {"Content-Type": "application/json"})
        response = client.getresponse()
        check(response.status == 200, f"server HTTP {response.status}")
        raw = response.read(8 * LIMIT + 1)
        check(len(raw) <= 8 * LIMIT, "oversized response")
        return json.loads(raw)
    finally:
        client.close()


def propose(source, instruction, *, retry=None, port=18090, limit=4096,
            replacements=(), require=(), protect=(), lines=None, send=complete):
    """Review raw output before returning it. No retry on transport or framing errors."""
    expected = contract(source, replacements)
    check(expected != source, "unchanged contract")
    if expected is not None:
        review(source, expected, require=require, protect=protect, lines=lines)
    primary = request(source, instruction, limit)
    if retry is not None:
        check(expected is not None, "retry requires an exact replacement contract")
        check(retry.strip() != instruction.strip(), "retry instruction must be different")
        alternate = request(source, retry, limit)
    candidate = extract(send(primary, port))
    if retry is not None and candidate != expected:
        print("first edit did not match, trying alternate instruction", file=sys.stderr)
        candidate = extract(send(alternate, port))
    check(expected is None or candidate == expected, "unexpected edits")
    return review(source, candidate, require=require, protect=protect, lines=lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", type=Path)
    parser.add_argument("instruction")
    parser.add_argument("--port", type=int, default=18090)
    parser.add_argument("--max-tokens", type=int, default=4096)
    parser.add_argument("--lines", type=int, nargs=2, metavar=("FIRST", "LAST"))
    parser.add_argument("--require", action="append", default=[])
    parser.add_argument("--protect", action="append", default=[])
    parser.add_argument("--replace", action="append", nargs=2, default=[], metavar=("OLD", "NEW"))
    parser.add_argument("--retry", metavar="TASK",
                        help="try a second instruction once if a complete response fails --replace")
    parser.add_argument("--raw", action="store_true", help="emit full output after exact replacement check")
    args = parser.parse_args()
    if args.raw and not args.replace:
        parser.error("--raw requires at least one --replace")
    try:
        check(0 < args.port < 65536, "bad port")
        check(args.file.is_file() and args.file.stat().st_size <= LIMIT, "expected a small regular file")
        data = args.file.read_bytes()
        source = data.decode("utf-8")
        candidate = propose(source, args.instruction, retry=args.retry, port=args.port,
                            limit=args.max_tokens, lines=args.lines, require=args.require,
                            protect=args.protect, replacements=args.replace)
        check(args.file.read_bytes() == data, "source changed during generation")
        output = candidate if args.raw else "".join(difflib.unified_diff(
            lf_lines(source), lf_lines(candidate), "input", "proposed"))
        sys.stdout.buffer.write(output.encode("utf-8"))
    except (OSError, http.client.HTTPException, TypeError, KeyError, ValueError, IndexError,
            AttributeError, RecursionError, OverflowError) as err:
        print(f"edit rejected ({type(err).__name__})", file=sys.stderr)
        if type(err) is ValueError:
            print(err, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
