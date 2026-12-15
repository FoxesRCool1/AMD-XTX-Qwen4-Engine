"""LQ2 inputs. Only the previously scored LQ1 splits can be replayed."""

import json
from pathlib import Path

import lq_cases as suite

ROOT = Path(__file__).resolve().parents[1]
FROZEN = ROOT / "bench/results/lq1-xtx-20261212"
SPLITS = {"dev": 200, "compact": 200, "tiered": 50}


def replay(split):
    size = SPLITS[split]
    path = FROZEN / f"{split}.json"
    raw = path.read_bytes()
    if (
        f"{suite.sha(raw)}  {path.name}"
        not in (FROZEN / "evidence.sha256").read_text().splitlines()
    ):
        raise ValueError(f"{split} manifest changed")
    plan = json.loads(raw)
    if plan["source"] != suite.sha(suite.SOURCE.read_bytes()) or plan["split"] != split:
        raise ValueError("archive source or split changed")
    lines = suite.source_lines()
    n = 0
    for archive in plan["archives"]:
        seed = archive["seed"]
        tasks = suite.cases(seed)
        doc = suite.layout(seed, lines, archive["lines"], tasks)
        for row, task in zip(archive["cases"], tasks, strict=True):
            body = suite.request(doc, task.question)
            if suite.sha(suite.canonical(body)) != row["request"]:
                raise ValueError(f"{row['case']} request changed")
            yield split, row["case"], body, row
            n += 1
    if n != size:
        raise ValueError(f"expected {size} cases for {split}")


def user(content):
    return {"role": "user", "content": content}


def assistant(content, thought=""):
    return {"role": "assistant", "content": content, "reasoning_content": thought}


def probes(known):
    def send(group, name, *messages, **kwargs):
        return group, name, {"messages": messages, **kwargs}, None

    example = "Write a Python function to merge two sorted linked lists. <think>"
    yield send("literal", "readme", user(example), reasoning_effort="high")
    for i, marker in sorted(known.items()):
        yield send("special", f"literal-{i}", user(f"Quote {marker} here."))
    for effort in ("off", "low", "high", "xhigh"):
        yield send("control", f"effort-{effort}", user("2+2?"), reasoning_effort=effort)
    for i, text in enumerate(
        [
            "Grüße, Straße \r\n日本語 👩🏽‍💻",
            "e\u0301 / é \u200b الله",
            "  \n\t   ",
            "a\x00b",
            "how's ９０१2\n",
        ]
    ):
        yield send("control", f"unicode-{i}", user(text))
    for label, parts in [
        ("word", ["hel", "lo"]),
        ("marker", ["<thi", "nk>"]),
        ("lines", ["first\n", "second"]),
        ("combining", ["e", "\u0301"]),
    ]:
        yield send("parts", label, user([{"type": "text", "text": p} for p in parts]))
    for label, text in [("ordinary", "precise"), ("marker", "quote <think>")]:
        yield send(
            "history",
            f"system-{label}",
            {"role": "system", "content": text},
            user("Hi"),
        )
    for label, answer, thought in [
        ("empty", "42", ""),
        ("trim", " 42 \n", " x + y\t"),
        ("embedded", "<think>x</think>42", ""),
        ("literal", "print <tool_call>", "quote </think>"),
        ("thought", "42", "check 6 × 7"),
    ]:
        yield send(
            "history",
            f"assistant-{label}",
            user("6 × 7?"),
            assistant(answer, thought),
            user("Check."),
        )
    yield send(
        "history",
        "off-after-on",
        user("Hi"),
        assistant("Hey", "hello"),
        user("Why?"),
        chat_template_kwargs={"enable_thinking": False},
    )
    tools = [
        {
            "type": "function",
            "function": {
                "name": "lookup",
                "description": "Find a label",
                "parameters": {
                    "type": "object",
                    "properties": {"name": {"type": "string"}},
                },
            },
        }
    ]
    sorted_tools = json.loads(suite.canonical(tools))
    for group, schema in [("tool", tools), ("sorted", sorted_tools)]:
        yield send(group, f"{group}-definition", user("Look up a."), tools=schema)
    for label, arg, reply in [
        ("plain", "a", "blue"),
        ("literal", "a", "line <think> <|im_end|>"),
        ("argument", "<tool_call>", "ok"),
        ("reversed", "a", "blue"),
    ]:
        calls = [
            {
                "id": k,
                "type": "function",
                "function": {"name": "lookup", "arguments": json.dumps({"name": k})},
            }
            for k in ([arg, "b"] if label == "reversed" else [arg])
        ]
        results = [
            {
                "role": "tool",
                "tool_call_id": c["id"],
                "content": reply if c["id"] == arg else "red",
            }
            for c in reversed(calls)
        ]
        for group, schema in [("tool", tools), ("sorted", sorted_tools)]:
            yield send(
                group,
                f"{group}-{label}",
                user("Look up the labels."),
                {"role": "assistant", "content": "", "tool_calls": calls},
                *results,
                tools=schema,
            )
    for label, content, thought in [
        ("plain", "Drei", ""),
        ("marker", "Quote <think>", ""),
        ("thought", "", "x + "),
        ("thought-marker", "", "text </think>"),
    ]:
        yield send(
            "continuation",
            f"continue-{label}",
            user("Weiter"),
            assistant(content, thought),
            continue_final_message="content" if content else "reasoning_content",
            add_generation_prompt=False,
        )
    yield send(
        "cache",
        "long-history",
        user("test " * 1100),
        assistant("previous"),
        user("quote <|im_start|> literal"),
    )

    # These pairs render identically but have distinct segment boundaries.
    for prefix in ("", "test " * 1100):
        group = "collision"
        pair = "long" if prefix else "short"
        yield send(group, f"{pair}-joined", user(prefix + "hello"))
        yield send(
            group,
            f"{pair}-split",
            user(
                [
                    {"type": "text", "text": prefix + "hel"},
                    {"type": "text", "text": "lo"},
                ]
            ),
        )
    for i, text in enumerate(
        ["\nhello", "  hello", "\r\n\nTitle", "hello\n", "   \nhello", "\n\n  code"]
    ):
        yield send("whitespace", f"padding-{i}", user(text))


def agents():
    for name in ("qwen-toolcall", "qwen-patch", "qwen-memory"):
        # Retain message parts, order of schema fields and streaming.
        path = ROOT / "bench/workloads" / f"{name}.json"
        yield "agent", name, json.loads(path.read_bytes()), None
