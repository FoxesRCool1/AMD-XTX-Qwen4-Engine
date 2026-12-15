"""Recompute warm and cold identity checks and display all measured medians, including regressions."""

import json
from pathlib import Path

from common import load, write
from compare_perf import ROOT, report
from tables import row, table


def hardware():
    sets = [
        ("Automatic prefill", "ref1 plain1 disabled1 shadow1 shadow2 disabled2 plain2 ref2"),
        (
            "Fixed 1,024-token prefill",
            "ref3 plain3 disabled3 shadow3 ref4 shadow4 disabled4 plain4 ref5",
        ),
    ]
    tags = [t for _, order in sets for t in order.split()]
    scores = report(tags)
    lines = [
        "# XTX timing ledger",
        "",
        "All builds used the same local XTX, single server, high clocks, Q8 KV, 131,072 context and frozen client. Values are five-seed medians per workload, except memory columns which show the highest recorded sample across cold and warm passes. The host n-gram table could not be locked under the shell memlock limit. Desktop use and CPU load were not held constant. No rental comparison or speedup claim is implied.",
        "",
        "Ref is the original executable, plain the default rebuild, disabled and shadow the same Blink-enabled build in different modes. Chunk records the effective prefill setting after model admission. The last automatic reference changed chunk size. Its timings cannot serve as a direct counterpoint to the earlier automatic candidates. The second series fixes that parameter. Cold and warm trials each include a separate warmup outside the five measured seeds.",
        "",
        "Output checks compare hash, prompt identity, seed, length, end reason, fresh and cached counts, drafts and accepted drafts. Timing columns use milliseconds. Decode and prefill use tokens per second. Memory uses MiB. A failed identity check omits that tag's timing and leaves the differing fields in the private summary.",
    ]
    for label, order in sets:
        lines += ["", "## " + label]
        lines += table(
            [
                "Build",
                "Chunk",
                "Workload",
                "Cold decode",
                "Cold prefill",
                "Cold TTFT",
                "Warm decode",
                "Warm cached",
                "Warm TTFT",
                "VRAM",
                "GTT",
            ]
        )
        for t in order.split():
            env = json.loads((ROOT / t / "cold.jsonl").read_text().splitlines()[0])
            chunk = env["run"]["server"]["entry"]["meta"]["engine"]["prefill_chunk_tokens"]
            if any(scores[t][s]["differences"] for s in ("cold", "warm")):
                lines.append(row(t, chunk, "failed", *(["—"] * 8)))
                continue
            for key in ("copy", "long", "reason"):
                cold, warm = (scores[t][s][key] for s in ("cold", "warm"))
                lines.append(
                    row(
                        t,
                        chunk,
                        key,
                        cold["tok_s"],
                        cold["prompt_tps"],
                        cold["ttft_ms"],
                        warm["tok_s"],
                        warm["cache_n"],
                        warm["ttft_ms"],
                        *(max(cold[k], warm[k]) for k in ("vram_used_mib", "gtt_used_mib")),
                    )
                )
    lines += [
        "",
        "## Direction by adjacent reference",
        "",
        "The cold comparison below uses the original first reference for all automatic 2,048-token candidates. The first fixed block uses ref3 and the reverse fixed block uses ref5. A minus sign on throughput or a plus sign on time is a regression. The central ref4 measurement provides a drift check. Every metric stays separate.",
    ]
    lines += table(
        ["Build", "Against", "Workload", "Decode Δ", "Prefill Δ", "Cold TTFT Δ", "Warm TTFT Δ"]
    )
    for anchor, order in [
        ("ref1", "plain1 disabled1 shadow1 shadow2 disabled2 plain2"),
        ("ref3", "plain3 disabled3 shadow3 ref4"),
        ("ref5", "shadow4 disabled4 plain4 ref4"),
    ]:
        for tag in order.split():
            for prompt in ("copy", "long", "reason"):
                cells = []
                for phase, k in [
                    ("cold", "tok_s"),
                    ("cold", "prompt_tps"),
                    ("cold", "ttft_ms"),
                    ("warm", "ttft_ms"),
                ]:
                    a, b = [scores[t][phase][prompt][k] for t in (anchor, tag)]
                    cells.append(f"{(b / a - 1) * 100:+.2f}%")
                lines.append(row(tag, anchor, prompt, *cells))
    write(Path("docs/decision/performance.md"), ("\n".join(lines) + "\n").encode())


def probes():
    results = {}
    for names in (
        ("refsingle1", "shadowsingle1", "advisesingle1", "missingsingle1"),
        ("refslots1", "shadowslots1"),
    ):
        for i, name in enumerate(names):
            records = load(ROOT / name / "api.json")
            for r in records:
                r.pop("elapsed", None)
            if i == 0:
                reference = records
            if records != reference or len(records) != 13:
                raise ValueError(f"{name} API difference")
            if (
                "amd_engine_requests_disconnected_total 1\n"
                not in (ROOT / name / "end.metrics").read_text()
            ):
                raise ValueError("no disconnect")
            results[name] = len(records)
    for i, name in enumerate(("refvision1", "shadowvision1")):
        rows = [
            json.loads(line)
            for line in Path(f"target/decision-ref/{name}.log").read_text().splitlines()
            if line.startswith("{")
        ]
        if len(rows) != 6:
            raise ValueError("incomplete image probes")
        for r in rows:
            r.pop("ttft_ms")
        if i == 0:
            control = rows
        elif control != rows:
            raise ValueError("changed image cache")
        results[name] = len(rows)
    write(ROOT / "api-parity.json", results)


if __name__ == "__main__":
    probes()
    hardware()
