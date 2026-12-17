"""Freeze and replay the LQ1 benchmark against one local AMD-Engine endpoint."""

import argparse
import http.client
import json
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lq_cases as suite

VERSION = "LQ1-v1"


class Local:
    def __init__(self, port):
        self.port = port

    def send(self, path, body=None):
        data = suite.canonical(body) if body is not None else None
        con = http.client.HTTPConnection("127.0.0.1", self.port, timeout=360)
        try:
            con.request(
                "GET" if data is None else "POST",
                path,
                data,
                {"Content-Type": "application/json"},
            )
            response = con.getresponse()
            result = json.loads(response.read())
            if response.status != 200:
                raise RuntimeError(
                    f"{path} returned {response.status}: {str(result)[:300]}"
                )
            return result
        finally:
            con.close()

    def encode(self, body, pieces=False):
        rendered = self.send("/apply-template", body)["prompt"]
        tokens = self.send(
            "/tokenize",
            {
                "content": rendered,
                "parse_special": True,
                "with_pieces": pieces,
                "add_special": False,
            },
        )["tokens"]
        raw = rendered.encode()
        offsets = None
        if pieces:
            offsets = []
            at = 0
            for tok in tokens:
                offsets.append(at)
                piece = tok["piece"]
                part = piece.encode() if isinstance(piece, str) else bytes(piece)
                if not raw.startswith(part, at):
                    raise ValueError(f"token piece mismatch at byte {at}")
                at += len(part)
            if at != len(raw):
                raise ValueError("incomplete prompt reconstruction")
            tokens = [x["id"] for x in tokens]
        return raw, tokens, offsets


def fit(api, size, seed, lines, cases):
    low, high = 128, len(lines)
    best = None
    while low <= high:
        n = (low + high) // 2
        doc = suite.layout(seed, lines, n, cases)
        _, ids, _ = api.encode(suite.request(doc, cases[0].question))
        diff = len(ids) - size
        if best is None or abs(diff) < best[0]:
            best = abs(diff), n
        if abs(diff) < 20:
            break
        if diff < 0:
            low = n + 1
        else:
            high = n - 1
    if best is None or best[0] > 128:
        raise ValueError(f"cannot fit archive at {size} tokens")
    return best[1]


def fingerprint(body, rendered, ids):
    return {
        "request": suite.sha(suite.canonical(body)),
        "rendered": suite.sha(rendered),
        "ids": suite.ids_hash(ids),
        "tokens": len(ids),
    }


def prepared(api, lines, name, size, seed, n):
    tasks = suite.cases(seed)
    doc = suite.layout(seed, lines, n, tasks)
    for i, case in enumerate(tasks):
        body = suite.request(doc, case.question)
        rendered, ids, offsets = api.encode(body, pieces=i == 0)
        if i == 0:
            # Evidence locations are shared by all questions in this archive.
            prefix_end = rendered.index(doc.encode()) + len(doc.encode())
            prefix = rendered[:prefix_end]
            starts = offsets
            end = next(j for j, v in enumerate(starts) if v >= prefix_end) - 1
            shared = ids[:end]
        if not rendered.startswith(prefix) or ids[:end] != shared:
            raise ValueError("unexpected template or prefix variation")
        if n and abs(len(ids) - size) > 192:
            raise ValueError("prompt outside token tolerance")
        yield (
            body,
            {
                "case": f"{name}-{i:02d}",
                "kind": case.tag,
                "question": case.question,
                "answers": list(case.answers),
                "evidence": [
                    suite.span(prefix, starts, line) for line in case.evidence
                ],
                "decoys": [
                    suite.span(prefix, starts, line) for line in case.distractors
                ],
                **fingerprint(body, rendered, ids),
            },
        )


def freeze_document(api, lines, name, size, seed, compact):
    n = 0 if compact else fit(api, size, seed, lines, suite.cases(seed))
    entries = [row for _, row in prepared(api, lines, name, size, seed, n)]
    print("frozen", name, n, "source lines", len(entries), "requests", flush=True)
    return {"archive": name, "size": size, "seed": seed, "lines": n, "cases": entries}


def freeze(api, split, path):
    if path.exists():
        raise FileExistsError(path)
    lines = suite.source_lines()
    plan = {
        "version": VERSION,
        "split": split,
        "source": suite.sha(suite.SOURCE.read_bytes()),
        "archives": [
            freeze_document(api, lines, *args, compact=split == "compact")
            for args in suite.documents(split)
        ],
    }
    with path.open("xb") as f:
        f.write(suite.canonical(plan) + b"\n")
    print("manifest", suite.sha(path.read_bytes()), flush=True)


def read_plan(path, digest=None):
    raw = path.read_bytes()
    if digest and suite.sha(raw) != digest:
        raise ValueError("manifest hash mismatch")
    plan = json.loads(raw)
    if plan["version"] != VERSION or plan["source"] != suite.sha(
        suite.SOURCE.read_bytes()
    ):
        raise ValueError("wrong benchmark version or source")
    return plan, suite.sha(raw)


def checked_tasks(api, plan, context):
    """Check all prompt hashes before any generation, including the warm-up."""
    lines = suite.source_lines()
    checked = []
    for group, (name, size, seed) in zip(
        plan["archives"], suite.documents(plan["split"]), strict=True
    ):
        if (group["archive"], group["size"], group["seed"]) != (name, size, seed):
            raise ValueError("wrong archive identity")
        n = group["lines"]
        if (n == 0) != (plan["split"] == "compact"):
            raise ValueError("archive length conflicts with split")
        candidates = prepared(api, lines, name, size, seed, n)
        for i, (entry, (body, fields)) in enumerate(
            zip(group["cases"], candidates, strict=True)
        ):
            if fields != entry:
                raise ValueError(
                    f"{name}-{i:02d} changed: {[k for k in fields if fields[k] != entry.get(k)]}"
                )
            if fields["tokens"] + body["max_tokens"] > context:
                raise ValueError(f"{name} exceeds context")
            checked.append((entry, body, False))
            if i == 0:
                checked.append((entry, body, True))
    return checked


def sample(api, entry, body, replay):
    start = time.monotonic_ns()
    result = api.send("/v1/chat/completions", body)
    elapsed = (time.monotonic_ns() - start) / 1e6
    t = result["timings"]
    if (
        t["prompt_n"] + t["cache_n"] != entry["tokens"]
        or result["usage"]["prompt_tokens"] != entry["tokens"]
    ):
        raise ValueError(f"prompt length mismatch at {entry['case']}")
    if replay and t["cache_n"] == 0:
        raise ValueError(f"no cached tokens at {entry['case']}")
    c = result["choices"][0]
    message = c["message"]
    text = message.get("content") or ""
    stop = c["finish_reason"]
    calls = bool(message.get("tool_calls"))
    stats = {
        k: t[k]
        for k in (
            "cache_n",
            "prompt_n",
            "prompt_ms",
            "ttft_ms",
            "predicted_n",
            "predicted_ms",
            "predicted_per_second",
            "draft_n",
            "draft_n_accepted",
        )
    }
    if t.get("slot_promotions") is not None:
        stats.update(slot_promotions=t["slot_promotions"], tier_ms=t["tier_ms"])
    return {
        "case": entry["case"],
        "kind": entry["kind"],
        "ids": entry["ids"],
        "replay": replay,
        "text": text,
        "stop": stop,
        "calls": calls,
        "reasoning": bool(message.get("reasoning_content")),
        "ms": elapsed,
        **stats,
        **suite.grade(text, stop, entry["answers"], calls),
    }


def run(api, args):
    plan, digest = read_plan(args.manifest, args.sha256)
    if plan["split"] == "holdout" and not args.final_evaluation:
        raise ValueError("reserved holdout requires --final-evaluation")
    if args.out.exists():
        raise FileExistsError(args.out)
    model = api.send("/v1/models")["data"][0]
    meta = model["meta"]
    config = meta["engine"]
    if config["seqs"] != 1 or config["kv"] != "q8_0" or config["spec_depth"] != 2:
        raise ValueError("LQ1 expects one sequence with Q8 K/V and two draft tokens")
    tasks = checked_tasks(api, plan, meta["n_ctx"])
    print(
        "verified", digest, len(tasks), "requests including cache repeats", flush=True
    )
    warm = suite.request("", suite.SOURCE.with_name("novel.txt").read_text())
    warm.pop("response_format")
    warm.update(max_tokens=64, cache_prompt=False)
    api.send("/v1/chat/completions", warm)
    with args.out.open("x", encoding="utf-8") as f:
        print(
            json.dumps({"manifest": digest, "meta": meta, "label": args.label}),
            file=f,
            flush=True,
        )
        for i, (entry, body, replay) in enumerate(tasks):
            if (args.out.parent / "STOP").exists():
                raise RuntimeError("STOP requested")
            row = sample(api, entry, body, replay)
            print(json.dumps(row, ensure_ascii=False), file=f, flush=True)
            if i % 10 == 0 or replay or row["cache_n"] < 1024:
                print(
                    i + 1,
                    entry["case"],
                    "reuse",
                    row["cache_n"],
                    "ms",
                    round(row["ms"]),
                    "exact",
                    row["exact"],
                    flush=True,
                )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", default=18176, type=int)
    sub = parser.add_subparsers(dest="action", required=True)
    create = sub.add_parser("freeze")
    create.add_argument("--split", choices=tuple(suite.SPLITS), required=True)
    create.add_argument("--manifest", type=Path, required=True)
    live = sub.add_parser("run")
    live.add_argument("--manifest", type=Path, required=True)
    live.add_argument("--sha256", required=True)
    live.add_argument("--label", required=True)
    live.add_argument("--out", type=Path, required=True)
    live.add_argument("--final-evaluation", action="store_true")
    args = parser.parse_args()
    api = Local(args.port)
    if args.action == "freeze":
        freeze(api, args.split, args.manifest)
    else:
        run(api, args)


if __name__ == "__main__":
    main()
