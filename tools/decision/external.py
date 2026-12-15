"""Optional R5 replay. No downloaded scripts, no GPU or remote inference."""

import argparse
import os
import subprocess
import time
from collections import Counter

from common import CFG, RUNS, checksum, load, problems, write
from plan import read


def run(out, fetch):
    base = RUNS / "external"
    for filename, meta in load(CFG / "external.json").items():
        path = base / filename
        if not path.exists() and fetch:
            path.parent.mkdir(parents=True, exist_ok=True)
            subprocess.run(["curl", "-fsSL", "--retry", "2", meta["url"], "-o", path], check=True)
        if path.stat().st_size != meta["bytes"] or checksum(path) != meta["sha256"]:
            raise ValueError("R5 hash mismatch")
    os.environ.update(HF_HUB_OFFLINE="1", CUDA_VISIBLE_DEVICES="", TOKENIZERS_PARALLELISM="false")
    import torch
    from transformers import AutoModelForSequenceClassification, AutoTokenizer

    torch.set_num_threads(2)
    data = read(out)
    bank = problems(data["cfg"])
    results = {}
    for name, mapping, limit in [
        ("ThinkingBudgetRouter", ["off", "low", "high"], 512),
        ("prompt-complexity-router-small", ["high", "low", "off"], 2048),
    ]:
        path = base / name
        tokenizer = AutoTokenizer.from_pretrained(path, local_files_only=True, trust_remote_code=False)
        model = (
            AutoModelForSequenceClassification.from_pretrained(
                path, local_files_only=True, trust_remote_code=False, use_safetensors=True
            )
            .cpu()
            .eval()
        )
        proposals = []
        with torch.inference_mode():
            for task in data["tasks"]:
                text = bank[task["id"]]["problem_statement"]
                start = time.monotonic()
                inputs = tokenizer(text, return_tensors="pt", truncation=True, max_length=limit)
                logits = model(**inputs).logits
                if not torch.isfinite(logits).all():
                    raise ValueError("invalid output")
                proposals.append(
                    {"proposal": mapping[logits.argmax().item()], "seconds": time.monotonic() - start}
                )
        print(name, Counter(p["proposal"] for p in proposals), flush=True)
        results[name] = proposals
    write(out / "external.json", {"plan": load(out / "lock.json"), "predictions": results})


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--fetch", action="store_true")
    run(RUNS / "pilot", p.parse_args().fetch)
