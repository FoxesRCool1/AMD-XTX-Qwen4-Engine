#!/usr/bin/env python3
"""One cold, templated context_probe request against a preloaded loopback server."""

import argparse
import json
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import context_probe as probe


def capture(args):
    api = probe.Local(args.port)
    model = api.send("/v1/models")["data"][0]
    meta = model["meta"]
    engine = meta["engine"]
    slot = api.send("/slots")[0]
    if slot["is_processing"] or slot["id_task"] != 0:
        raise ValueError("use a new dedicated server before the first chat")
    if not (
        meta["n_ctx"] == args.ctx == engine["ctx"] == engine["seq_ctx"]
        and engine["seqs"] == 1
        and engine["kv"] == "q8_0"
        and engine["spec_depth"] == args.spec
        and engine["prefill_chunk_tokens"] == 2048
        and not engine["host_expert_layers"]
        and args.tokens + args.max_tokens <= args.ctx
    ):
        raise ValueError("execution profile differs from requested plan")
    if engine.get("prefill_batch_tokens", 2048) != args.batch:
        raise ValueError("unexpected routed expert batch")
    args.model = model["id"]
    args.edit, args.warm = False, True  # Preserve checkpoint policy, require zero hits.
    before = time.perf_counter()
    shape = probe.fit(api, args)
    body, ids, gold, fields = probe.prepare(api, args, shape)
    prepare_ms = (time.perf_counter() - before) * 1e3
    if args.reference:
        with args.reference.open() as f:
            ref = json.loads(next(f))
        for key in ("ids", "tokens", "rendered", "request", "facts"):
            if fields[key] != ref[key]:
                raise ValueError(f"{key} differs from reference before inference")
    result = probe.chat(api, body)
    probe.check_counts(result, len(ids), False, 0)
    if not result["answer"] or result["stop"] not in ("stop", "length"):
        raise ValueError("no complete response")
    grade = probe.grade(
        result["answer"], result["stop"], gold, probe.records(args.seed)[1]
    )
    row = dict(
        kind="cold",
        run_id=args.run_id,
        seed=args.seed,
        model=args.model,
        engine=engine,
        target=args.tokens,
        max_tokens=args.max_tokens,
        prepare_ms=prepare_ms,
        model_ttft_ms=result["timings"]["ttft_ms"],
        instance=meta["instance_id"],
        **fields,
        **result,
        **grade,
    )
    row["answer_sha256"] = probe.sha(result["answer"].encode())
    with args.out.open("x") as f:
        print(json.dumps(row, separators=(",", ":"), allow_nan=False), file=f)
    print(
        args.run_id,
        len(ids),
        result["timings"]["prompt_n"],
        result["visible_ttft_ms"],
        row["answer_sha256"],
        row["correct"],
    )
    if args.reference and ref["answer_sha256"] != row["answer_sha256"]:
        raise ValueError("visible answer changed")


def main():
    arg = argparse.ArgumentParser(description=__doc__)
    arg.add_argument("--run-id", required=True)
    arg.add_argument("--port", type=int, required=True)
    arg.add_argument("--tokens", type=int, required=True)
    arg.add_argument("--ctx", type=int, required=True)
    arg.add_argument("--seed", type=int, default=1)
    arg.add_argument("--spec", type=int, choices=[0, 1, 2], default=2)
    arg.add_argument("--max-tokens", type=int, default=128)
    arg.add_argument("--batch", type=int, choices=[2048, 4096, 8192], default=2048)
    arg.add_argument("--reference", type=Path)
    arg.add_argument("--out", type=Path, required=True)
    capture(arg.parse_args())


if __name__ == "__main__":
    main()
