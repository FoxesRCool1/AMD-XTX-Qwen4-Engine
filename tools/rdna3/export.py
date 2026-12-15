"""Export raw SERIAL loopback probes. Use companion NAME.server and optional NAME.mem logs."""
import csv
import json
from pathlib import Path
import sys


def parse(path):
    raw = [json.loads(s) for s in path.read_text().splitlines()]
    meta = raw[0]["engine"]
    if not raw[-1].get("passed"):
        raise ValueError(f"{path}: incomplete run")
    turns = raw[1:-1]
    log = path.with_suffix(".server").read_text().splitlines()
    transfers, startup, load = [], "", ""
    for line in log:
        if line.startswith("transfer stage="):
            fields = dict(s.split("=") for s in line.split()[1:])
            stage = fields.pop("stage")
            if stage != ("load" if not transfers else "request"):
                raise ValueError("use one serial client per fresh worker")
            transfers.append({k: float(v) if "_" in k and not k.startswith("bar_") else int(v)
                              for k, v in fields.items()})
        elif line.startswith('{"startup_s"'):
            startup = round(json.loads(line)["startup_s"], 4)
        elif line.startswith("engine: model loaded in "):
            load = line.split()[4]
    if transfers and len(transfers) != len(turns)+1:
        raise ValueError(f"{path}: missing counters")
    mem = path.with_suffix(".mem")
    memory = {}
    if mem.exists():
        rows = [list(map(int, row.split()[1:])) for row in mem.read_text().splitlines()]
        memory = dict(min_available_kib=min(r[0] for r in rows),
                      min_vram_free=min(r[1] for r in rows), max_gtt=max(r[2] for r in rows))
    for i, turn in enumerate(turns):
        if not all(turn["recall"]):
            raise ValueError(f"{path}: incomplete recall on {turn['turn']}")
        t = turn["timings"]
        events = t["cache_events"]
        park = next((e for e in events if e["kind"] == "park"), {})
        restore = next((e for e in events if e["kind"] == "restore"), {})
        row = dict(run=path.stem, turn=turn["turn"], startup_s=startup, load_s=load,
                   **{k: meta[k] for k in ("seq_ctx","kv_hot","seqs","host_expert_layers","prefill_chunk_tokens")},
                   prompt=t["cache_n"]+t["prompt_n"], reused=t["cache_n"], read=t["prompt_n"],
                   output=t["predicted_n"], visible_s=round(turn["visible_s"], 5),
                   wall_s=round(turn["wall_s"], 5), prefill_s=round(t["prompt_ms"]/1000, 5),
                   decode_tps=round(t["predicted_per_second"], 2), swap_ms=round(t["swap_ms"], 3),
                   resume=t["resume"], retained=restore.get("retained"), evicted=t["evicted_n"],
                   recall="".join(str(int(x)) for x in turn["recall"]), sha256=turn["sha256"])
        for key in ("result reason tokens handed requested_bytes kv_bytes checkpoint_bytes token_bytes "
                    "minimum_bytes before_bytes budget_bytes slots_used slot_limit failed_need_bytes "
                    "failed_free_bytes host_before_bytes host_after_bytes host_peak_bytes reserve_bytes").split():
            row["park_"+key] = park.get(key)
        row.update(t["cache_memory"])
        row.update(memory)
        if transfers:
            for k, v in transfers[i+1].items():
                row[k] = round(v-transfers[i][k], 7)
                if i == 0:
                    row["load_"+k] = transfers[0][k]
        yield row


if __name__ == "__main__":
    data = [row for arg in sys.argv[1:] for row in parse(Path(arg))]
    if not data:
        raise SystemExit("Pass at least one .out file")
    w = csv.DictWriter(sys.stdout, list(dict.fromkeys(k for row in data for k in row)), lineterminator="\n")
    w.writeheader()
    w.writerows(data)
