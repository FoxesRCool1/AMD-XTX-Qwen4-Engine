"""Private, synthetic variants. Adapted from the supplied Lab view and oracle."""

import ast
import hashlib
import inspect
import itertools

ORDER = list(map("".join, itertools.permutations("RFPS")))
NAMES = (
    ("load", "key", "slot"),
    ("fetch", "limit", "size"),
    ("save", "name", "path"),
    ("send", "port", "host"),
)


def questions(case, padding=0):
    """The answer key never travels to the worker."""
    fn, x, y = NAMES[case % len(NAMES)]
    mods = ["alpha", "beta"]
    params = [x, y][:: (-1 if case % 3 == 1 else 1)]
    decl = [f"{m}.py | def {fn}(*, {arg}): ..." for m, arg in zip(mods, params)]
    result = {}
    for key in "RFPS":
        active = (case % 2) ^ (key == "F")
        noise = (case // 2 % 2) ^ (key == "P")
        real = f"client.py | from {mods[active]} import {fn}"
        other = f"log.py | from {mods[noise]} import audit"
        lines = [real, *decl, other] if case % 2 else [*decl, other, real]
        opts = [x, y] if key != "S" else [y, x]
        lines.extend(f"{label}) {fn}({arg}=1)" for label, arg in zip("AB", opts))
        result[key] = "\n".join(
            [
                f"Task {case:03d}." + " pad" * padding,
                "Static Python exercise. Each excerpt is from a separate file.",
                "Which call in client.py binds successfully? Reply with exactly A or B.",
                *lines,
            ]
        )
    return result


def oracle(text):
    exports, candidates = {}, {}
    for line in text.splitlines():
        if ".py | " in line:
            path, src = line.split(".py | ")
            (node,) = ast.parse(src).body
            if path == "client":
                module, name = node.module, node.names[0].name
            elif isinstance(node, ast.FunctionDef):
                (arg,) = node.args.kwonlyargs
                exports[path, node.name] = inspect.Signature(
                    [inspect.Parameter(arg.arg, inspect.Parameter.KEYWORD_ONLY)]
                )
        elif line.startswith(("A) ", "B) ")):
            call = ast.parse(line[3:], mode="eval").body
            candidates[line[0]] = call.func.id, call.keywords[0].arg
    answers = []
    for label, (fn, arg) in candidates.items():
        if name != fn:
            raise ValueError("function mismatch")
        try:
            exports[module, name].bind(**{arg: 1})
        except TypeError:
            continue
        answers.append(label)
    (answer,) = answers
    return answer


def hashes(views):
    return {k: hashlib.sha256(v.encode()).hexdigest() for k, v in views.items()}


def verdict(answers):
    if set(answers) != set("RFPS") or any(
        a not in ("A", "B") for a in answers.values()
    ):
        return None
    r = answers["R"]
    return {
        "flip": answers["F"] != r,
        "stable": answers["P"] == r,
        "order": answers["S"] != r,
    }
