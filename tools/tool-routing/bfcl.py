"""BFCL through a thin adapter. Data, schema conversion and AST checker come unchanged from the
pinned official package. A sample of an open benchmark, not a leaderboard run and not blind."""

import ast
import copy
import json
import random
import re
import sys
import types

import common
import evaluate

HOME = common.RUNS / "external/bfcl"
WHEEL = "3bb6dfa5f0c68ad403c9ec50b00db2bb3b4cc9b38ab1ff33f48fe30d853d3a0a"
SAMPLE = {"multiple": 40, "live_multiple": 40, "parallel_multiple": 30, "irrelevance": 40}
NAME = "amd-engine"


def package():
    """The official functions. Only the table of hosted models is replaced, it needs 35 SDKs."""
    if common.sha(HOME / "w.whl") != WHEEL:
        raise ValueError("unexpected BFCL package")
    sys.path.insert(0, str(HOME / "pkg"))
    table = types.ModuleType("bfcl_eval.constants.model_config")
    table.MODEL_CONFIG_MAPPING = {NAME: types.SimpleNamespace(underscore_to_dot=True)}
    sys.modules["bfcl_eval.constants.model_config"] = table
    from bfcl_eval.constants.enums import Language, ModelStyle
    from bfcl_eval.constants.type_mappings import GORILLA_TO_OPENAPI
    from bfcl_eval.eval_checker.ast_eval.ast_checker import ast_checker

    source = (HOME / "pkg/bfcl_eval/model_handler/utils.py").read_text()
    wanted = [n for n in ast.parse(source).body if isinstance(n, ast.FunctionDef)
              and n.name in ("_cast_to_openai_type", "convert_to_tool")]
    scope = {"copy": copy, "re": re, "ModelStyle": ModelStyle, "GORILLA_TO_OPENAPI": GORILLA_TO_OPENAPI}
    exec(compile(ast.Module(wanted, []), "bfcl_eval/model_handler/utils.py", "exec"), scope)

    def tools(functions):
        made = scope["convert_to_tool"](functions, GORILLA_TO_OPENAPI, ModelStyle.OPENAI_COMPLETIONS)
        return [t.get("function", t) for t in made]

    def check(entry, calls, category):
        return ast_checker(entry["function"], calls, entry["truth"], Language.PYTHON, category, NAME)["valid"]

    return tools, check


def entries(category):
    base = HOME / "pkg/bfcl_eval/data"
    rows = [json.loads(line) for line in (base / f"BFCL_v4_{category}.json").read_text().splitlines() if line]
    answers = base / "possible_answer" / f"BFCL_v4_{category}.json"
    truth = {}
    if answers.is_file():
        truth = {r["id"]: r["ground_truth"] for r in map(json.loads, answers.read_text().splitlines())}
    return [{**r, "category": category, "truth": truth.get(r["id"])} for r in rows
            if len(r["question"]) == 1]


def sample(seed=407):
    rng = random.Random(seed)
    return {c: sorted(rng.sample(entries(c), n), key=lambda r: r["id"]) for c, n in SAMPLE.items()}


def pool(rows, tools, path):
    """Every function of the given tasks as one catalog. The first version of a name wins."""
    kept, catalog = {}, []
    for row in rows:
        for f in tools(row["function"]):
            text = common.sha(f)
            if f["name"] not in kept and re.fullmatch(r"[A-Za-z0-9_-]{1,64}", f["name"]):
                if len(json.dumps(f["parameters"])) <= 16384:
                    kept[f["name"]] = text
                    catalog.append(f)
    path.write_text(json.dumps({"version": 1, "servers": [{"name": "bfcl", "tools": [
        {"name": f["name"], "description": f["description"], "parameters": f["parameters"],
         "effects": ["read"]} for f in catalog]}]}))
    usable = []
    for row in rows:
        need = [{re.sub(r"\.", "_", name) for name in call} for call in row["truth"] or []]
        version = {f["name"]: common.sha(f) for f in tools(row["function"])}
        if need and all(len(n) == 1 and kept.get(next(iter(n))) == version.get(next(iter(n))) for n in need):
            usable.append({**row, "needs": [[f"bfcl/{next(iter(n))}" for n in need]],
                           "query": " ".join(m["content"] for m in row["question"][0] if m["role"] == "user"),
                           "group": row["id"], "kind": row["category"]})
    return {f["name"]: f for f in catalog}, usable


def retrieval(out):
    """CPU only. Which share of BFCL requests still sees its function after selection?"""
    tools, _ = package()
    rows = entries("multiple") + entries("live_multiple")
    path = common.RUNS / "bfcl-pool.json"
    functions, usable = pool(rows, tools, path)
    report = {"source": "BFCL v4 multiple and live_multiple", "wheel": WHEEL, "functions": len(functions),
              "requests": len(usable), "excluded_other_version": len(rows) - len(usable), "arms": {}}
    scores = {}
    for arm in "CDE":
        report["arms"][arm] = {}
        for k in evaluate.DEPTHS[1:]:
            got = common.rank(usable, evaluate.ARMS[arm], k=k, catalog=path)
            scores[arm, k] = evaluate.score(usable, got)
            s = evaluate.summary(scores[arm, k])
            report["arms"][arm][str(k)] = {x: s[x] for x in ("requests", "covered", "recall", "mrr", "tokens", "p95_us")}
    report["paired"] = {f"{b}-{a}@{k}": {**(r := evaluate.bootstrap(scores[a, k], scores[b, k], draws=2000)),
                                         "verdict": evaluate.verdict(r)}
                        for a, b in (("C", "D"), ("C", "E"), ("D", "E")) for k in (5, 8)}
    out.write_text(json.dumps(report, indent=1))
    return report


def calls_of(reply):
    """The checker's form: [{name: {argument: value}}]."""
    calls = []
    for c in reply["choices"][0]["message"].get("tool_calls") or []:
        calls.append({c["function"]["name"]: json.loads(c["function"]["arguments"])})
    return calls


def grade(row, calls, check):
    if row["category"] == "irrelevance":
        return not calls
    names = {re.sub(r"\.", "_", f["name"]) for f in row["function"]}
    if any(name not in names for c in calls for name in c):
        return False  # The pool can offer a name the official entry does not describe.
    return bool(calls) and bool(check(row, calls, row["category"]))


def live(url, out, post, effort="low"):
    """Official candidates first, then the pooled arms on the same requests."""
    tools, check = package()
    chosen = sample()
    path = common.RUNS / "bfcl-sample-pool.json"
    functions, usable = pool(chosen["multiple"] + chosen["live_multiple"], tools, path)

    def ask(arm, row, offered):
        body = {"messages": row["question"][0], "tools": offered, "tool_choice": "auto", "max_tokens": 4096,
                "temperature": 0, "seed": 11, "reasoning_effort": effort}
        record = {"arm": arm, "id": row["id"], "category": row["category"], "offered": len(offered)}
        try:
            reply = post(url, body)
            t = reply["timings"]
            calls = calls_of(reply)
            record |= {"valid": grade(row, calls, check), "calls": len(calls), "finish": reply["choices"][0]["finish_reason"],
                       "prompt_tokens": reply["usage"]["prompt_tokens"], "cached": t["cache_n"], "prefill_ms": t["prompt_ms"],
                       "decode_ms": t["predicted_ms"], "generated": reply["usage"]["completion_tokens"]}
        except Exception as e:  # A failed request stays in the denominator.
            record |= {"valid": False, "error": f"{type(e).__name__}: {e}"}
        with out.open("a") as f:
            f.write(json.dumps(record) + "\n")

    for rows in chosen.values():
        for row in rows:
            ask("official", row, [{"type": "function", "function": f} for f in tools(row["function"])])
    everything = [{"type": "function", "function": functions[n]} for n in sorted(functions)]
    for row in usable:
        ask("pool-B", row, everything)
    for arm in "CDE":
        for row, got in zip(usable, common.rank(usable, evaluate.ARMS[arm], k=5, catalog=path), strict=True):
            names = [i.split("/", 1)[1] for i in got["selection"]["ids"]]
            ask(f"pool-{arm}", row, [{"type": "function", "function": functions[n]} for n in names])


if __name__ == "__main__":
    result = retrieval(common.RUNS / "bfcl-retrieval.json")
    print({k: v for k, v in result.items() if k not in ("arms", "paired")})
    for arm, ks in result["arms"].items():
        print(arm, {k: (round(v["covered"], 3), round(v["tokens"])) for k, v in ks.items()}, "p95 us", round(ks["5"]["p95_us"]))
    for k, v in result["paired"].items():
        print(k, {a: (round(b, 3) if isinstance(b, float) else b) for a, b in v.items()})
