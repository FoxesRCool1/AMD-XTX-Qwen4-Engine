"""Existing local vision fixture, five rewrites. No grading by model answer."""

import json
import os
import sqlite3
import subprocess
import sys
from pathlib import Path

dest = Path(sys.argv[1]).resolve()
project = dest / "project"
project.mkdir()
image = Path("refs/vision/img/small100.png").resolve()
env = dict(os.environ, AMD_AGENT_HOME=str(dest / "state"))
args = [
    "target/release/amd-engine",
    "agent",
    "chat",
    "--json",
    "--workspace",
    project,
    "--backend",
    "native",
    "--ctx",
    "65536",
    "--kv",
    "q8",
    "--effort",
    "off",
    "--mmproj",
    str(Path.home() / "Downloads/Qwen4-35B-A3B-mmproj-BF16.gguf"),
    "--attach",
    image,
    "--attach",
    image,
]
lines = ["/pin Always retain the original image."]
for n in range(5):
    lines += [
        f"Describe the image in one sentence, round {n}.",
        "One more sentence.",
        "/compact",
    ]
lines += ["Describe the image in one sentence.", "/recall"]
with (dest / "engine.log").open("w") as log:
    p = subprocess.run(
        args,
        check=False,
        input="\n".join(lines) + "\n",
        stdout=subprocess.PIPE,
        stderr=log,
        env=env,
        text=True,
        timeout=300,
    )
    (dest / "trace.jsonl").write_text(p.stdout)
    p.check_returncode()
rows = [json.loads(line)["data"] for line in p.stdout.splitlines()]
assert len(rows[-1]["attachments"]) == 1 and len(rows[-1]["pins"]) == 1
db = sqlite3.connect(next(dest.rglob("history.sqlite")))
events = [
    (k, json.loads(d))
    for k, d in db.execute("select kind,data from events order by seq")
]
db.close()
compactions = [d for k, d in events if k == "compact"]
usage = [d["usage"]["prompt_tokens_details"] for k, d in events if k == "reply"]
assert (
    len(compactions) == 5
    and len(usage) == 11
    and all(u["image_tokens"] > 0 for u in usage)
)
(dest / "result.json").write_text(
    json.dumps(
        {"compactions": compactions, "images": [u["image_tokens"] for u in usage]}
    )
)
print("compactions", len(compactions), "images", [u["image_tokens"] for u in usage])
