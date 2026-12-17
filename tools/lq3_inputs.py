"""Freeze LQ3 matched pairs from the two scored development runs only."""

import argparse
import bisect
import itertools
import json
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lq_report
from lq2_cases import FROZEN, replay, suite
from lq2_reference import Reference


def pairs(plan, outcomes):
    # Maximal matching within archive and kind, minimum total absolute distance
    # in mean evidence position. Sorted 1-D assignment has no crossing edges.
    matches = {}
    for archive in plan["archives"]:

        def depth(row):
            spans = row["evidence"]
            return sum(a + b for a, b in spans) / (2 * len(spans))

        cases = [r for r in archive["cases"] if r["evidence"]]
        for kind in sorted({r["kind"] for r in cases}):
            groups = [
                sorted(
                    [
                        r
                        for r in cases
                        if r["kind"] == kind and outcomes[r["case"]] == flag
                    ],
                    key=depth,
                )
                for flag in (True, False)
            ]
            small, big = sorted(groups, key=len)

            def cost(chosen, small=small):
                return sum(
                    abs(depth(x) - depth(y)) for x, y in zip(small, chosen, strict=True)
                )

            closest = min(itertools.combinations(big, len(small)), key=cost)
            for x, y in zip(small, closest, strict=True):
                pair = 1 + len(matches) // 2
                matches[x["case"]] = matches[y["case"]] = pair
    return matches


def matched():
    frozen = (FROZEN / "evidence.sha256").read_text().splitlines()
    for name in ("dev.json", "first.jsonl", "second.jsonl"):
        if f"{suite.sha((FROZEN / name).read_bytes())}  {name}" not in frozen:
            raise ValueError(f"{name} changed")
    raw = (FROZEN / "dev.json").read_bytes()
    plan = json.loads(raw)
    runs = [
        lq_report.check_run(FROZEN / name, plan, suite.sha(raw))[1]
        for name in ("first.jsonl", "second.jsonl")
    ]
    if any(
        lq_report.signature(a) != lq_report.signature(b)
        for a, b in zip(*runs, strict=True)
    ):
        raise ValueError("unstable LQ1 labels")
    outcomes = {r["case"]: r["exact"] for r in runs[0] if not r["replay"]}
    return pairs(plan, outcomes), outcomes


def value_spans(row, rendered, starts):
    # Freeze answer-bearing subspans separately. A hit on an identifier in
    # a definition need not include its value. Search only the gold records.
    spans = []
    for answer in row["answers"]:
        raw = answer.encode()
        offsets = []
        for a, b in row["evidence"]:
            text = rendered[starts[a] : starts[b]]
            if text.count(raw) > 1:
                raise ValueError("ambiguous answer within record")
            if raw in text:
                offsets.append(starts[a] + text.index(raw))
        if len(offsets) != 1:
            raise ValueError("answer must occur once among the evidence")
        i = offsets[0]
        spans.append(
            [
                bisect.bisect_right(starts, i) - 1,
                bisect.bisect_left(starts, i + len(raw)),
            ]
        )
    return spans


def prepare(reference, work):
    matches, outcomes = matched()
    ref = Reference(reference)
    work.mkdir()
    manifest = []
    for _, name, body, row in replay("dev"):
        if name not in matches:
            continue
        segments, ids = ref.encode(body)
        rendered = "".join(s[0] for s in segments).encode()
        if (
            suite.ids_hash(ids) != row["ids"]
            or suite.sha(rendered) != row["rendered"]
            or len(ids) != row["tokens"]
        ):
            raise ValueError(f"{name} LQ2 parity lost")
        starts = []
        offset = 0
        for word in ids:
            starts.append(offset)
            offset += len(ref.bpe.decode_single_token_bytes(word))
        question = row["question"].encode()
        q0, q1 = suite.span(rendered, starts, row["question"])
        if not rendered.endswith(
            question
            + suite.FORMAT.encode()
            + b"<|im_end|>\n<|im_start|>assistant\n<think></think>"
        ):
            raise ValueError(f"{name} suffix")
        if not (
            0 < len(ids) - q0 <= 128
            and all(0 <= a < b < q0 for a, b in row["evidence"] + row["decoys"])
        ):
            raise ValueError(f"{name} invalid spans")
        target = suite.canonical(sorted(row["answers"])).decode()
        forced = ref.tokenize_segment(target)
        record = {
            **row,
            "pair": matches[name],
            "values": value_spans(row, rendered, starts),
            "exact": outcomes[name],
            "q0": q0,
            "q1": q1,
            "target": target,
            "forced": forced,
        }
        manifest.append(record)
        (work / f"{name}.bin").write_bytes(struct.pack(f"<{len(ids)}I", *ids))
    if len(manifest) != 48:
        raise ValueError("expected 24 pairs")
    (work / "manifest.json").write_bytes(suite.canonical(manifest) + b"\n")
    print(
        len(manifest),
        "cases",
        sum(r["tokens"] - r["q0"] - 1 + len(r["forced"]) for r in manifest),
        "queries",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("work", type=Path)
    args = parser.parse_args()
    prepare(args.reference.resolve(), args.work)
