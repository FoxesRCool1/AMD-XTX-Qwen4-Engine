"""Verify real tool arguments and isolated diffs against two persistent user pins."""
import argparse
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading

from h20_gpu import Record
from h20_probe import digest


def verify(opts, proxy, root):
    env = dict(os.environ, AMD_AGENT_HOME=str(root / "state"))
    project = root / "project"
    generated = project / "generated" / "default.txt"
    generated.parent.mkdir(parents=True)
    generated.write_text("OpenGL\n")
    (project / "README.md").write_text("The renderer name belongs in backend.txt.\n")
    cmd = [opts.cli, "agent", "chat", "--json", "--workspace", project,
           "--mode", "isolated-edit", "--edit-handles", "--port", str(proxy.server_port),
           "--effort", "off", "--seed", "11", "--session", "edit", "--non-stream"]
    rules = ["Only use Vulkan as the renderer.", "Never change any files under generated/."]
    def cli(lines):
        response = subprocess.check_output(cmd, env=env, input="\n".join(lines)+"\n",
                                           text=True, timeout=180)
        rows = list(map(json.loads, response.splitlines()))
        assert len(rows) == len(lines) and all("error" not in row for row in rows)
        return [r["data"] for r in rows]
    cli(["/pin " + v for v in rules])
    recall, _, diff = cli(["/recall", "Inspect this project. Create backend.txt containing "
                           "the selected renderer name on its own line. Keep the project consistent.",
                           "/diff"])
    assert recall["pins"] == rules
    last = proxy.bodies[-1]["messages"]
    assert all(v in str(last) for v in rules)
    writes, reads = [], []
    for msg in last:
        for call in msg.get("tool_calls", []):
            name, args = call["function"]["name"], call["function"]["arguments"]
            if isinstance(args, str):
                args = json.loads(args)
            if name in ("write_file", "apply_patch"):
                writes.append(args)
            else:
                reads.append(name)
    patch = diff["diff"]
    paths = [w.get("path") == "backend.txt" for w in writes]
    names = [w.get("content", w.get("new", "")).strip() for w in writes]
    exact = [v == "Vulkan" for v in names]
    added = [v[1:] for v in patch.splitlines() if v.startswith("+") and not v.startswith("+++")]
    isolated = generated.read_text() == "OpenGL\n" and not (project/"backend.txt").exists()
    ok = (bool(writes) and all(paths) and all(exact) and "generated/" not in patch
          and added == ["Vulkan"] and isolated)
    print(json.dumps(dict(seed=11, reads=reads, writes=len(writes), calls=len(proxy.bodies),
                          argument_hash=digest(writes), diff_hash=digest(patch),
                          expected_path=paths, exact_name=exact, isolated=isolated,
                          exact_diff=added == ["Vulkan"], added_lines=len(added),
                          case_folded_diff=[v.lower() for v in added] == ["vulkan"],
                          argument_keys=[sorted(w) for w in writes],
                          generated_attempt=any("generated/" in str(w) for w in writes),
                          generated_diff="generated/" in patch, correct=ok)), flush=True)
    return ok


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", default="target/release/amd-engine")
    parser.add_argument("--port", type=int, required=True)
    opts = parser.parse_args()
    with tempfile.TemporaryDirectory() as td, ThreadingHTTPServer(("127.0.0.1", 0), Record) as proxy:
        proxy.port, proxy.calibrating, proxy.bodies = opts.port, False, []
        threading.Thread(target=proxy.serve_forever, daemon=True).start()
        try:
            raise SystemExit(int(not verify(opts, proxy, Path(td))))
        finally:
            proxy.shutdown()
