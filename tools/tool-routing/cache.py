"""K0-K3: which tokens the engine can keep. The CPU stage is exact about tokens and only
models checkpoints. `live` replays the same requests on a server and reads its counters."""

import copy
import json
import os
import re
import sqlite3
import subprocess
import tempfile
import urllib.request
from contextlib import closing
from pathlib import Path

import common
import fake

# Compare cache strategies on the deterministic active ranking. The historical
# hybrid series remains separate until the model has a measured quality profile.
STRATEGIES = {"K0": ["--tool-routing", "all"],
              "K1": ["--tool-routing", "bm25", "--tool-cache", "k1"],
              "K2": ["--tool-routing", "bm25", "--tool-cache", "k2"],
              "K3": ["--tool-routing", "bm25", "--tool-cache", "k3"],
              "K2+K3": ["--tool-routing", "bm25", "--tool-cache", "mixed"]}
# Six turns that change subject and come back (A, B, C, A, plain, D).
PLAN = {"reported about the export": ("tickets__find_tickets", {"query": "export"}, "search issues in the tracker"),
        "customers have no order": ("database__run_query", {"sql": "select count(*) from customers"}, "run a read-only SQL query"),
        "search service runs": ("deploy__service_status", {"service": "search", "environment": "production"}, "deployed version and health of a service"),
        "issue 381 say": ("tickets__get_ticket", {"id": 381}, "read one issue from the tracker"),
        "calendar on Thursday": ("calendar__list_events", {"day": "Thursday"}, "list appointments of a day")}
TURNS = ["What bugs were reported about the export?", "How many customers have no order? Count them in the database.",
         "Which version of the search service runs in production?", "What does issue 381 say exactly?",
         "Summarize that in one sentence.", "What is on the calendar on Thursday?"]
CHUNK, MARK = 2048, "<|im_start|>"
MODEL = os.path.expanduser("~/Downloads/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf")
# Frozen T20 control. Each group gives its length and steps with zero
# reuse on the original server. Both runs use the same order.
CONTROL = {
    ("K0", 4096): (11, ()),
    ("K1", 4096): (12, (0, 1, 3, 5, 7, 9, 10)),
    ("K2", 4096): (12, (0, 1, 3, 5, 7, 9, 10)),
    ("K3", 4096): (16, ()),
    ("K0", 32768): (11, ()),
    ("K2", 32768): (16, (0, 1, 4, 7, 10, 14)),
    ("K3", 32768): (16, ()),
}


def render(body):
    """Prompt text and token IDs from the engine's own template and tokenizer, without a GPU."""
    env = dict(os.environ, AMD_ENGINE_MODEL=os.getenv("AMD_ENGINE_MODEL", MODEL))
    out = subprocess.run([common.CLI, "render"], input=json.dumps(body), env=env, text=True,
                         capture_output=True, check=True).stdout
    text, tail = out.rsplit("\n---\n", 1)
    return text, json.loads(tail.split("tokens: ", 1)[1])


def filler(tokens, salt=0):
    """Source text of a given real token count, within about one percent."""
    text = (common.REPO / "bench/workloads/long128k.txt").read_text()[salt * 997:].replace("\n", " ")
    size = int(tokens * 3.6)
    for _ in range(3):
        n = len(render({"messages": [{"role": "user", "content": text[:size]}]})[1])
        size = int(size * tokens / n)
    return text[:size]


def capture(strategy, context, salt=0, catalog=common.CATALOG):
    """The requests the agent really sends when a model takes the shortest allowed path."""
    server = fake.Endpoint(fake.Ideal(PLAN), window=1 << 20)
    try:
        with tempfile.TemporaryDirectory() as tmp:
            project = Path(tmp) / "project"
            project.mkdir()
            (project / "README.md").write_text("# Demo\n")
            env = dict(os.environ, AMD_AGENT_HOME=f"{tmp}/state")
            if path := common.assets():
                env["AMD_DECISION_ASSETS"] = str(path)
            first = "Keep this reference text for later. " + filler(context * 15 // 16, salt)
            lines = [f"{first} End of the text. {TURNS[0]}", *TURNS[1:]]
            cmd = [common.CLI, "agent", "chat", "--workspace", project, "--json", "--non-stream",
                   "--port", server.port, "--stable-tool-results", "--per-call", "1024",
                   "--tool-catalog", catalog, *STRATEGIES[strategy]]
            out = subprocess.run(cmd, input="\n".join(lines) + "\n", env=env, text=True,
                                 capture_output=True, check=True, timeout=300).stdout
            rows = [json.loads(line) for line in out.splitlines()]
            with closing(sqlite3.connect(next(Path(tmp).glob("state/**/history.sqlite")))) as db:
                routes = [json.loads(d) for (d,) in db.execute("select data from events where kind='tool_route'")]
            if why := {r["fallback"] for r in routes if r["fallback"]}:
                raise RuntimeError(f"not the variant under test: {why}")
            bad = [r for r in rows if "error" in r]
            if bad or len(rows) != len(lines):
                raise RuntimeError(bad or "missing turns")
            solved = [r["data"]["answer"] == "Answer from the result." for r in rows]
    finally:
        server.close()
    for body in server.requests:
        for key in ("metadata", "stream", "stream_options"):
            body.pop(key, None)
    return server.requests, sum(solved)


def common_prefix(a, b):
    n = 0
    for x, y in zip(a, b):
        if x != y:
            break
        n += 1
    return n


def modelled(previous, ids, marks):
    """Tokens evaluated again if only prompt checkpoints exist. A model, not a measurement."""
    if previous is None:
        return len(ids)
    same = min(common_prefix(previous, ids), len(ids) - 1)
    points = [0, same // CHUNK * CHUNK, *(m for m in marks if m <= same)]
    if same == len(previous):
        points.append(same)
    return len(ids) - max(points)


def cpu(strategies, contexts, out):
    out.mkdir(parents=True, exist_ok=True)
    report = {"kind": "token-exact prompts, modelled checkpoints", "rows": []}
    im_start = render({"messages": [{"role": "user", "content": "x"}]})[1][0]
    for context in contexts:
        for strategy in strategies:
            bodies, solved = capture(strategy, context)
            (out / f"{strategy}-{context}.json").write_text(json.dumps(bodies))
            previous, steps = None, []
            for body in bodies:
                _, ids = render(body)
                heads = [i for i, t in enumerate(ids) if t == im_start][1:3]
                _, plain = render({k: v for k, v in body.items() if k != "tools"})
                steps.append({"tokens": len(ids), "tools": len(body["tools"]),
                              "schema_tokens": len(ids) - len(plain),
                              "common_prefix": None if previous is None else common_prefix(previous, ids),
                              "fresh": modelled(previous, ids, heads)})
                previous = ids
            report["rows"].append({"strategy": strategy, "routing": STRATEGIES[strategy][1],
                                   "context": context, "requests": len(bodies),
                                   "tool_turns_solved": solved, "start_tokens": steps[0]["tokens"],
                                   "fresh_first": steps[0]["fresh"],
                                   "fresh_after": sum(s["fresh"] for s in steps[1:]),
                                   "block_changes": sum(a["tools"] != b["tools"] for a, b in zip(bodies, bodies[1:])),
                                   "steps": steps})
            row = report["rows"][-1]
            print({k: v for k, v in row.items() if k != "steps"}, flush=True)
    return report


def changes(body):
    """What one edit of the tool block leaves of the common prefix. All token-exact."""
    _, base = render(body)
    routed = [t for t in body["tools"] if "__" in t["function"]["name"]]
    other = copy.deepcopy(routed[0])
    other["function"]["name"] = "zeta__new_tool"

    def edit(change):
        new = copy.deepcopy(body)
        change(new)
        return new

    def first(new):
        return next(t for t in new["tools"] if "__" in t["function"]["name"])["function"]

    cases = {
        "same tools, next user message": lambda b: b["messages"].append({"role": "user", "content": "go on"}),
        "new tool at the end": lambda b: b["tools"].append(other),
        "one tool removed": lambda b: b["tools"].pop(),
        "description changed": lambda b: first(b).update(description="Another text."),
        "parameter added": lambda b: first(b)["parameters"]["properties"].update(extra={"type": "string"}),
        "other role, other system text": lambda b: b["messages"][0].update(content="You review changes."),
        "history compacted": lambda b: b["messages"][1].update(content="[shortened] " + b["messages"][1]["content"][-400:]),
    }
    rows = []
    for name, change in cases.items():
        new = edit(change)
        _, ids = render(new)
        same = common_prefix(base, ids)
        rows.append({"change": name, "before": len(base), "after": len(ids), "common_prefix": same,
                     "reusable_at_checkpoints": len(base) if same == len(base) else same // CHUNK * CHUNK})
    return rows


def official(bodies, template):
    """The pinned official Jinja file against the engine's renderer, character by character."""
    from jinja2 import Environment

    env = Environment(trim_blocks=True, lstrip_blocks=True, extensions=["jinja2.ext.loopcontrols"])
    env.filters["tojson"] = lambda v, **_: json.dumps(v, ensure_ascii=False)
    env.globals["raise_exception"] = lambda text: (_ for _ in ()).throw(ValueError(text))
    # A marker for training masks. It renders nothing, and plain Jinja does not know it.
    source = re.sub(r"\{%(-?)\s*(end)?generation\s*(-?)%\}", r"{%\1 if true \3%}{% endif %}", Path(template).read_text())
    compiled = env.from_string(source)
    result = []
    for body in bodies:
        messages = copy.deepcopy(body["messages"])
        for m in messages:
            for c in m.get("tool_calls", []):
                c["function"]["arguments"] = json.loads(c["function"]["arguments"])
        want = compiled.render(messages=messages, tools=body["tools"], add_generation_prompt=True)
        got, _ = render(body)
        result.append(want == got)
    return {"requests": len(result), "equal": sum(result), "template": common.sha(Path(template))}


# ---- card stage. The guard starts the server, this only sends requests. ----
def post(url, body):
    req = urllib.request.Request(url + "/v1/chat/completions", json.dumps(body).encode(),
                                 {"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=300) as r:
        return json.load(r)


def flush(url):
    """Push earlier conversations out of the parked set, so every sequence starts cold."""
    text = (common.REPO / "bench/workloads/novel.txt").read_text()
    for i in range(4):
        post(url, {"messages": [{"role": "user", "content": f"{i} " + text[i * 4000:i * 4000 + 9000]}],
                   "max_tokens": 1, "temperature": 0, "chat_template_kwargs": {"enable_thinking": False}})


def live(url, source, strategies, contexts, out, passes=2):
    rows = []
    for n in range(passes):
        for context in contexts:
            for strategy in strategies[::-1] if n % 2 else strategies:
                flush(url)
                for i, body in enumerate(json.loads((source / f"{strategy}-{context}.json").read_text())):
                    r = post(url, {**body, "max_tokens": 8, "temperature": 0, "seed": 11})
                    t = r["timings"]
                    rows.append({"pass": n, "strategy": strategy, "context": context, "step": i,
                                 "prompt_tokens": r["usage"]["prompt_tokens"],
                                 **{k: t.get(k) for k in ("prefix_n", "cache_n", "prompt_n", "prompt_ms",
                                                          "predicted_n", "predicted_ms", "resume", "evicted_n")}})
                    with out.open("a") as f:
                        f.write(json.dumps(rows[-1]) + "\n")
    return rows


def parity(url, source, strategies, contexts, out):
    """The same request after its history and on an empty cache. Calls and text must agree."""
    rows = []
    for context in contexts:
        for strategy in strategies:
            flush(url)
            bodies = json.loads((source / f"{strategy}-{context}.json").read_text())
            fixed = {"max_tokens": 160, "temperature": 0, "seed": 11,
                     "chat_template_kwargs": {"enable_thinking": False}}
            warm = [post(url, {**b, **fixed}) for b in bodies]
            for i, (body, a) in enumerate(zip(bodies, warm, strict=True)):
                b, c = (post(url, {**body, **fixed, "cache_prompt": False}) for _ in range(2))

                def key(r):
                    m = r["choices"][0]["message"]
                    return [m.get("content"), [c["function"] for c in m.get("tool_calls") or []]]
                rows.append({"strategy": strategy, "context": context, "step": i,
                             "cached": a["timings"]["cache_n"], "fresh_cached": b["timings"]["cache_n"],
                             "equal": key(a) == key(b), "calls_equal": key(a)[1] == key(b)[1],
                             "fresh_repeats": key(b) == key(c)})
                with out.open("a") as f:
                    f.write(json.dumps(rows[-1]) + "\n")
    return rows


def control(url, source, pairs, out):
    """Reused against a verified cold start with identical request options.

    Before TR10, even equal options could give different cuts. The server
    runs without parked conversations. One unrelated prompt clears the live one.
    """
    other = (common.REPO / "bench/workloads/novel.txt").read_text()
    fixed = {"max_tokens": 160, "temperature": 0, "seed": 11, "chat_template_kwargs": {"enable_thinking": False}}

    def key(r):
        m = r["choices"][0]["message"]
        return [m.get("content"), [c["function"] for c in m.get("tool_calls") or []]]

    def cold(body, n):
        post(url, {"messages": [{"role": "user", "content": f"{n} {other[:3000]}"}], "max_tokens": 1, "temperature": 0})
        r = post(url, {**body, **fixed})
        if r["timings"]["cache_n"]:
            raise RuntimeError("not a cold start")
        return key(r)

    n = 0
    for strategy, context in pairs:
        print("control", strategy, context, flush=True)
        bodies = json.loads((source / f"{strategy}-{context}.json").read_text())
        fresh = []
        for body in bodies:
            n += 1
            fresh.append(cold(body, n))
        warm = [post(url, {**b, **fixed}) for b in bodies]
        for i, (body, a, w) in enumerate(zip(bodies, fresh, warm, strict=True)):
            b = key(w)
            row = {"strategy": strategy, "context": context, "step": i, "cached": w["timings"]["cache_n"],
                   "prefix": w["timings"]["prefix_n"], "prompt_n": w["timings"]["prompt_n"],
                   "prompt_ms": w["timings"]["prompt_ms"],
                   "equal": a == b, "calls_equal": a[1] == b[1]}
            if a != b:
                n += 1
                row |= {"fresh_repeats": cold(body, n) == a, "fresh": a, "reused": b}
                # The path the first comparison used, kept to explain its result.
                row["uncached_path"] = key(post(url, {**body, **fixed, "cache_prompt": False}))
            with out.open("a") as f:
                f.write(json.dumps(row, ensure_ascii=False) + "\n")
