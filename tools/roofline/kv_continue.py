"""Audit a dedicated, guarded long-context worker after a cold RF prompt."""

import argparse
import http.client
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kv_capture import RF, metrics, probe


def reject_overflow(api, body, output):
    before = metrics(api.port)
    con = http.client.HTTPConnection("127.0.0.1", api.port, timeout=60)
    try:
        con.request(
            "POST",
            "/v1/chat/completions",
            probe.canonical({**body, "max_tokens": output}),
            {"Content-Type": "application/json"},
        )
        reply = con.getresponse()
        if reply.status != 400:
            raise ValueError(f"overflow returned HTTP {reply.status}")
        error = json.loads(reply.read())["error"]
        if error["type"] != "exceed_context_size_error":
            raise ValueError(error)
    finally:
        con.close()
    after = metrics(api.port)
    for k in ("requests_pending", "prompt_tokens_total", "tokens_predicted_total"):
        if before[k] != after[k]:
            raise ValueError(f"worker changed on rejection: {k}")
    return error


def change(api, body, ids, fields, idx, seed):
    current = probe.records(seed)[0]
    replacement = probe.records(seed + idx)[2]
    old = probe.record(probe.NAMES[idx], current[idx], 2026)
    new = probe.record(probe.NAMES[idx], replacement, 2026)
    text = body["messages"][0]["content"]
    if text.count(old) != 1:
        raise ValueError("ambiguous record")
    edited = {**body, "messages": [{"role": "user", "content": text.replace(old, new)}]}
    rendered, tokens, _ = api.encode(edited)
    left, right = fields["facts"][idx]
    common = probe.prefix(ids, tokens)
    if not (left <= common < right and ids[right:] == tokens[right:]):
        raise ValueError("edit crossed record boundaries")
    current[idx] = replacement
    return edited, tokens, current, probe.fingerprint(edited, rendered, tokens)


def run(api, args, log):
    model = api.send("/v1/models")["data"][0]
    engine = model["meta"]["engine"]
    args.model = model["id"]
    args.warm = True
    args.seed = 1
    args.max_tokens = 128
    ctx = engine["seq_ctx"]
    if engine["seqs"] != 1 or engine["capabilities"]["internal_positions"] != 0:
        raise ValueError("unexpected context contract")
    shape = (20169, 62) if args.tokens == 500000 else probe.fit(api, args)
    body, ids, truth, fields = probe.prepare(api, args, shape)
    if args.tokens == 500000 and fields["ids"] != RF:
        raise ValueError("RF fingerprint changed")
    old = probe.records(args.seed)[1]
    error = reject_overflow(api, body, ctx - len(ids) + 1)
    print(json.dumps({"case": "overflow", "error": error}), file=log, flush=True)

    def send(kind, request, fingerprint, expected, common=0, compare=None):
        answer = probe.chat(api, request, nanoseconds=True)
        row = dict(case=kind, common=common, **fingerprint, **answer)
        row.update(probe.grade(answer["answer"], answer["stop"], expected, old))
        print(json.dumps(row, allow_nan=False), file=log, flush=True)
        probe.check_counts(answer, fingerprint["tokens"], common > 0, common)
        t = answer["timings"]
        if (
            t["prefix_n"] > common
            or not answer["visible_ttft_ns"]
            or answer["stop"] != "stop"
        ):
            raise ValueError(f"{kind}: invalid prefix or incomplete generation")
        if compare and answer["answer"] != compare["answer"]:
            raise ValueError(f"{kind}: continuation differs from cold")
        return answer

    first = send("cold", body, fields, truth)
    send("identical", body, fields, truth, len(ids), first)
    follow = {
        **body,
        "messages": body["messages"]
        + [
            {"role": "assistant", "content": first["answer"]},
            {
                "role": "user",
                "content": "Repeat those IDs in reverse service order. " + probe.FORMAT,
            },
        ],
    }
    rendered, previous, _ = api.encode(follow)
    common = probe.cached_prefix(api, ids, first, previous)
    if common < fields["facts"][-1][1]:
        raise ValueError("lost prompt on append")
    send(
        "append",
        follow,
        probe.fingerprint(follow, rendered, previous),
        truth[::-1],
        common,
    )
    # A cold job can evict the live session. Apply edits cumulatively first,
    # then compare each saved answer with its own uncached recomputation.
    controls = []
    for idx, label in [(0, "early"), (2, "middle"), (4, "late")]:
        edited, tokens, expected, fp = change(api, body, ids, fields, idx, args.seed)
        common = probe.prefix(previous, tokens)
        for i in range(idx):
            expected[i] = truth[i]
        result = send(label, edited, fp, expected, common)
        cold = {**edited, "cache_prompt": False}
        controls.append((label, cold, fp, expected, result))
        body, ids, truth, previous = edited, tokens, expected, tokens
    for label, cold, fp, expected, result in controls:
        send(
            label + "-cold",
            cold,
            {**fp, "request": probe.sha(probe.canonical(cold))},
            expected,
            compare=result,
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--tokens", type=int, default=500000)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    with args.out.open("x") as log:
        run(probe.Local(args.port), args, log)
