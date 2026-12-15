"""Rebuild CPU reference inputs from the frozen LQ2 development IDs and grade a run."""

import argparse
import json
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lq4_trace
from lq2_cases import replay, suite
from lq2_reference import Reference

CUT = 79872
EOG = {248044, 248046, 248063, 248064, 248065}


def prepare(native, out):
    expected = {
        name: r["ids"]
        for _, name, _, r in replay("dev")
        if name.startswith(lq4_trace.ARCHIVE)
    }
    ids = {}
    with native.open() as f:
        for record in map(json.loads, f):
            name = record["name"]
            if record["group"] != "dev" or name not in expected:
                continue
            if name in ids or suite.ids_hash(record["ids"]) != expected[name]:
                raise ValueError(f"{name} duplicate or changed IDs")
            ids[name] = record["ids"]
    if ids.keys() != expected.keys() or len(ids) != 50:
        raise ValueError("incomplete 80K slice")
    prefix = next(iter(ids.values()))[:CUT]
    if len(prefix) != CUT or any(v[:CUT] != prefix for v in ids.values()):
        raise ValueError("different prefix")
    with (out / "batch.tok").open("w") as f:
        print(*prefix, file=f)
        for name, v in sorted(ids.items()):
            print(name, *v[CUT:], file=f)
    (out / "prefix.tok").write_text(",".join(map(str, prefix[:4096])))


def json_only(raw):
    # Mirror the nonstreaming server on these finite JSON replies. Keep
    # truncation and the schema check separate from stripping a code fence.
    s = raw.lstrip()
    if s.startswith("```") and "\n" in s:
        s = s.split("\n", 1)[1].rstrip().removesuffix("```").strip()
    if s.startswith(("[", "{")):
        try:
            _, end = json.JSONDecoder().raw_decode(s)
        except ValueError:
            return s
        return s[:end]
    return s


def parse(line, name, answers, decoder):
    case, top, rank, logp, empty_rank, empty_logp, *words = line.split()
    ids = list(map(int, words))
    if (
        case != name
        or not 1 <= len(ids) <= 48
        or ids[0] != int(top)
        or EOG.intersection(ids[:-1])
        or not all(0 <= v < 248320 for v in ids)
    ):
        raise ValueError("misaligned output")
    for r, p, target in [(rank, logp, 1143), (empty_rank, empty_logp, 1249)]:
        if not (
            1 <= int(r) <= 248320 and math.isfinite(float(p)) and float(p) <= 0
        ) or (int(top) == target and int(r) != 1):
            raise ValueError("invalid opener")
    ended = ids[-1] in EOG
    if not ended and len(ids) != 48:
        raise ValueError("short output")
    text = decoder(ids[:-1] if ended else ids)
    stop = "stop" if ended else "length"
    reply = json_only(text)
    r, p = (rank, logp) if answers else (empty_rank, empty_logp)
    return dict(
        case=name,
        top=int(top),
        opener_rank=int(r),
        opener_logp=float(p),
        raw=text,
        text=reply,
        stop=stop,
        **suite.grade(reply, stop, answers),
    )


def grade(path, ref):
    cases = lq4_trace.rows()
    names = sorted(n for n in cases if n.startswith(lq4_trace.ARCHIVE))
    ref = Reference(ref)
    if ref.bpe.decode([1143]) != '["' or ref.bpe.decode([1249]) != "[]":
        raise ValueError("unexpected opener IDs")
    for name, line in zip(names, path.read_text().splitlines(), strict=True):
        a, b, task = cases[name]
        r = parse(line, name, task.answers, ref.bpe.decode)
        r.update(ids=a["ids"], original=a["exact"], rounded=b["exact"])
        print(suite.canonical(r).decode())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["prepare", "grade"])
    parser.add_argument("input", type=Path)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    (prepare if args.command == "prepare" else grade)(args.input, args.directory)


if __name__ == "__main__":
    main()
