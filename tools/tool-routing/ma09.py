"""Paired retrieval only. Freeze the six new fixture projects before any scoring."""

import json
import statistics
import subprocess
import sys
from pathlib import Path

import cache
import common
import evaluate

ARMS = ("rules", "bm25", "blink", "hybrid", "adaptive")
K, BUDGET = 5, 2048


def holdout(previous, path):
    groups = {}
    tasks = []
    seen = {common.words(r["query"]) for r in previous}
    for line in (common.CONFIG / "ma09.tsv").read_text().splitlines():
        if line.startswith("#"):
            continue
        repo, names, desc, en, de = line.split("\t")
        tools = groups.setdefault(repo, {})
        if desc != "-":
            assert names not in tools
            tools[names] = {
                "name": names,
                "description": desc,
                "effects": ["read"],
                "parameters": {
                    "type": "object",
                    "properties": {"key": {"type": "string"}},
                },
            }
        need = [] if names == "-" else [[f"{repo}/{n}" for n in names.split("+")]]
        assert names == "-" or all(n in tools for n in names.split("+"))
        for lang, text in (("en", en), ("de", de)):
            key = common.words(text)
            assert key not in seen
            seen.add(key)
            tasks.append(
                {
                    "id": f"{repo}/{names}/{lang}",
                    "group": repo,
                    "kind": lang,
                    "needs": need,
                    "query": text,
                }
            )
    old = json.loads(common.CATALOG.read_text())["servers"]
    assert not set(groups).intersection(s["name"] for s in old)
    assert len(groups) == 6 and len(tasks) == 48
    servers = [{"name": k, "tools": list(v.values())} for k, v in groups.items()]
    # Keep every existing distractor. None of the new tools has training examples.
    path.write_text(
        json.dumps({"version": 1, "servers": old + servers}, ensure_ascii=False)
    )
    return tasks


def functions(catalog):
    raw = subprocess.run(
        [common.BIN, "show", catalog, "--features"],
        check=True,
        capture_output=True,
        text=True,
    )
    return {r["id"]: r["function"] for r in map(json.loads, raw.stdout.splitlines())}


def schema_costs(functions, rows, scores):
    # The prompt includes the same user message in both previews.
    for i, task in enumerate(rows):
        prices = {}

        def length(ids, prices=prices, task=task):
            if ids not in prices:
                body = {
                    "messages": [{"role": "user", "content": task["query"]}],
                    "tools": [functions[k] for k in ids],
                }
                prices[ids] = len(cache.render(body)[1])
            return prices[ids]

        plain = length(())
        for samples in scores.values():
            row = samples[i]
            assert row["id"] == task["id"]
            row["schema_tokens_35b"] = length(tuple(row["selected"])) - plain


def run(rows, catalog, folder, split):
    scores = {}
    for mode in ARMS:
        outputs = common.rank(
            rows,
            mode,
            k=K,
            budget=BUDGET,
            bundle=folder / "bundle" if mode == "adaptive" else None,
            catalog=catalog,
        )
        samples = evaluate.score(rows, outputs)
        for task, sample, reply in zip(rows, samples, outputs, strict=True):
            assert reply["used"] == mode and not reply["fallback"], reply["fallback"]
            assert reply["selection"]["conflict"] is None
            if mode == "adaptive":
                assert any(r["probability"] is not None for r in reply["ranked"])
            sample.update(
                split=split,
                query_hash=common.sha(task["query"].encode()),
                selected=reply["selection"]["ids"],
                expected=task["needs"],
            )
        scores[mode] = samples

    schema_costs(functions(catalog), rows, scores)
    summary = {}
    with (folder / f"{split}.jsonl").open("w") as out:
        for mode, samples in scores.items():
            for sample in samples:
                print(json.dumps(sample, ensure_ascii=False), file=out)
            need = [s for s in samples if s["needs"]]
            none = [s for s in samples if not s["needs"]]
            summary[mode] = {
                "required": len(need),
                "complete": sum(s["covered"] for s in need),
                "without_need": len(none),
                "empty": sum(not s["shown"] for s in none),
                "mean_schema_tokens_35b": statistics.mean(
                    s["schema_tokens_35b"] for s in samples
                ),
                "mean_shown": statistics.mean(s["shown"] for s in samples),
                "paired_vs_bm25": evaluate.bootstrap(scores["bm25"], samples),
            }
    return {"catalog": common.sha(catalog), "tasks": len(rows), "methods": summary}


def main(folder):
    subprocess.run(["sha256sum", "-c", "configs/tool-routing/ma09.sha256"], check=True)
    previous = common.verify()
    catalog = folder / "new-catalog.json"
    cases = holdout(previous, catalog)
    bundle = folder / "bundle/bundle.json"
    head = json.loads(bundle.read_text())
    assert head["data"] == common.sha(common.CONFIG / "splits.json")
    assert head["purpose"] == "shadow" and head["seeds"] == [11, 29, 47]
    summary = {
        "arms": list(ARMS),
        "k": K,
        "schema_estimate_limit": BUDGET,
        "bundle": common.sha(bundle),
        "ranker": common.sha(common.BIN),
        "renderer": common.sha(common.CLI),
        "encoder": head["encoder"],
        "tokenizer": head["tokenizer"],
        "profiles": {
            "Qwen4-35B-A3B": "template cost only",
            "Qwen3.8-27B": "reserved, text-only binding, no tool support",
        },
        "development": run(
            [r for r in previous if r["split"] == "validation"],
            common.CATALOG,
            folder,
            "development",
        ),
        "new_projects": run(cases, catalog, folder, "new_projects"),
    }
    (folder / "comparison.json").write_text(json.dumps(summary, indent=2) + "\n")
    for mode, values in summary["new_projects"]["methods"].items():
        print(mode, values)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
