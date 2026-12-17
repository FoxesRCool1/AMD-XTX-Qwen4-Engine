"""Status per test ID, one summary table, and no claim the evidence does not carry."""

import csv
import json

import common

ISOLATION = ("isolated_host", "secret_selection", "grader_hidden", "no_workspace_mount", "frozen_before_draw")
IDS = {"T01": "routing off equals the base client", "T02": "alias collision, changed tool",
       "T03": "right withdrawn before the call", "T04": "cut stream, repeated call ID, killed writer",
       "T05": "test questions, stale evidence", "T06": "quote, negation, tool text",
       "T07": "German, English, misspelled, look-alikes", "T08": "missed tool is found, search ends",
       "T09": "no tool needed", "T10": "several accepted ways", "T11": "local stdio and HTTP MCP servers",
       "T12": "100 tools, one manual skill", "T13": "encoder missing, wrong or slow",
       "T14": "reference encoder against Rust", "T15": "new ranking, same tool block",
       "T16": "prefill per strategy", "T17": "foreign or invalid handle",
       "T18": "new session, adapter, MTP or image", "T19": "shadow changes nothing",
       "T20": "reused against fresh inference", "T21": "roles and slots", "T22": "edited or overlapping split",
       "T23": "missing grader isolation", "T24": "small sample"}


def blindness(setup):
    """Open unless every condition is recorded as true."""
    return "blind" if all(setup.get(k) is True for k in ISOLATION) else "open"


def load(name):
    path = common.RUNS / name
    return json.loads(path.read_text()) if path.is_file() else None


def rows():
    out = []
    for split in ("dev", "validation"):
        data = load(f"retrieval-{split}.json") or {"arms": {}}
        for arm, depths in data["arms"].items():
            for k, r in depths.items():
                if isinstance(r, dict):
                    out.append({"stage": "retrieval", "split": split, "arm": arm, "k": k,
                                "covered": r.get("covered"), "recall": r.get("recall"),
                                "tokens": r.get("tokens"), "shown": r.get("shown"), "p95_us": r.get("p95_us")})
    for r in (load("cache-cpu.json") or {"rows": []})["rows"]:
        out.append({"stage": "cache-cpu", "split": r["context"], "arm": r["strategy"],
                    "requests": r["requests"], "tokens": r["start_tokens"], "fresh_after": r["fresh_after"]})
    for name, r in ((load("agent.json") or {}).get("arms") or {}).items():
        out.append({"stage": "agent", "split": "dev", "arm": name, **{k: v for k, v in r.items() if not isinstance(v, (dict, list))}})
    return out


def export():
    """The aggregate that may be tracked: no prompts, answers, paths or session names."""
    def keep(name, *keys):
        data = load(name) or {}
        return {k: data[k] for k in keys if k in data}

    data = {"manifest": common.sha(common.CONFIG / "splits.json"),
            "retrieval_dev": keep("retrieval-dev.json", "arms", "paired"),
            "retrieval_validation": keep("retrieval-validation.json", "arms", "paired"),
            "bfcl_retrieval": keep("bfcl-retrieval.json", "functions", "requests", "excluded_other_version", "arms", "paired"),
            "cache_cpu": [{k: v for k, v in r.items() if k != "steps"} for r in (load("cache-cpu.json") or {"rows": []})["rows"]],
            "cache_changes": (load("cache-cpu.json") or {}).get("changes"), "cache_live": keep("cache-live.json", "rows", "least_prefill", "guards_clean"),
            "parity": load("parity.json"), "control": load("control.json"), "tr10": load("tr10.json"),
            "agent": keep("agent.json", "kind", "arms", "paired"),
            "bfcl": keep("bfcl-live.json", "label", "arms", "paired"), "encoder": load("encoder.json"), "template": load("template.json"),
            "status": load("status.json")}
    (common.REPO / "docs/tool-routing-results.json").write_text(json.dumps(data, indent=1) + "\n")


def write():
    table = rows()
    fields = sorted({k for r in table for k in r}, key=lambda k: (k not in ("stage", "split", "arm", "k"), k))
    with (common.RUNS / "summary.csv").open("w", newline="") as f:
        w = csv.DictWriter(f, fields)
        w.writeheader()
        w.writerows(table)
    return len(table)
