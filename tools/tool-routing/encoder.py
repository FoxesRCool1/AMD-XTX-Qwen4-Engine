"""T14: the Rust vectors behind the ranking against the pinned Model2Vec release. CPU only."""

import json
import sys

import common
import numpy as np


def check(limit=1e-3):
    from model2vec import StaticModel

    path = common.assets()
    model = StaticModel.from_pretrained(str(path.resolve()))
    if model.embedding.dtype != np.int8 or model.embedding.shape != (250000, 256):
        raise ValueError("unexpected reference weights")

    def embed(text):
        v = np.asarray(model.encode([text], max_length=None)[0], dtype=np.float64)
        n = np.linalg.norm(v)
        return v / n if n else v

    catalog = json.loads(common.CATALOG.read_text())
    tools = {}
    for s in catalog["servers"]:
        for t in s["tools"]:
            name = t["name"].replace("_", " ").replace("-", " ")
            what = embed(f"{name}. {t['description']} {', '.join(t['synonyms'])}")
            ask = sum(embed(i) for i in t["intents"][:3])
            tools[f"{s['name']}/{t['name']}"] = np.stack([what, ask / np.linalg.norm(ask)])
    rows = [*common.requests(), *({"query": q} for q in (
        "Grüße, Öl & Äpfel", "def add(a,b):\n    return a+b", "😅", "x", "Straße " * 400))]
    results = common.rank(rows, "blink", k=8)
    worst, swaps, near, top = 0.0, 0, 0, 0
    for row, res in zip(rows, results, strict=True):
        q = embed(row["query"][:100000])
        want = {i: float((m @ q).max()) for i, m in tools.items()}
        got = {r["id"]: r["cosine"][1] for r in res["ranked"] if r["cosine"]}
        if not got and not q.any():
            continue
        # Long requests are cut in the middle by design, the reference is not.
        if len(row["query"]) < 1000:
            worst = max([worst, *(abs(want[i] - got[i]) for i in tools)])
            a = sorted(want, key=lambda i: (-want[i], i))[:8]
            b = [r["id"] for r in sorted(res["ranked"], key=lambda r: r["cosine"][0])][:8]
            top += 1
            if a != b:
                gap = max(abs(want[x] - want[y]) for x, y in zip(a, b))
                near += gap < 1e-6
                swaps += gap >= 1e-6
    report = {"tools": len(tools), "requests": top, "max_abs_cosine_error": worst, "limit": limit,
              "rank_changes": swaps, "near_tie_swaps": near,
              "status": "passed" if worst <= limit and not swaps else "failed"}
    print(json.dumps(report))
    return report


if __name__ == "__main__":
    sys.exit(check()["status"] != "passed")
