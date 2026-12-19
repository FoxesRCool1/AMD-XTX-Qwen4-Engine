"""Produce stdin fixtures for guarded h20_logits. The oracle stays outside."""

import argparse
import json

from probe4_cases import oracle, questions


def curve(case):
    q = questions(case, 29)
    swap = q["S"].splitlines()[-2:]
    flips = ["\n".join(q[k].splitlines()[:-2] + swap) for k in "FP"]
    for k, v in zip("FP", flips, strict=True):
        assert oracle(v) != oracle(q[k])
    return [list(questions(case).values()), [*q.values(), *flips]]


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--curve", action="store_true")
    p.add_argument("cases", type=int, nargs="+", choices=range(12))
    args = p.parse_args()
    for case in args.cases:
        for inputs in (
            curve(case) if args.curve else [list(questions(case, 29).values())]
        ):
            print(json.dumps(inputs))
