# Step 28 · One session across three model processes

[Results](../../../bench/results/H00-20261216/step28/results.md) · [Session driver](../../../tools/harness/h00_28_demo.py) · [HTTP observer](../../../tools/harness/h00_28_transport.py)

The demo uses the retained C binaries from the [regression run](step27.md#repeat) and a temporary project with its own local Git remote. It starts with two pins, a project codename and a release color.

1. Qwen4 35B runs natively on the RX 7900 XTX. It reads `app.py` and edits `x = 1` to `x = 2` in the session. A separate CLI process runs the Python test against that snapshot. The project still contains the original bytes.
2. A read-only native chat reopens the session and answers a readiness request. The runner checks VRAM residency. It uses `/compact` until the active context contains no tool messages. The session retains the archived tool results, edited version, test snapshot and pins.
3. The client previews `/model-switch PORT messages` without generating a completion. During `--apply`, a loopback observer holds the synthetic load probe before forwarding it to llama.cpp. The client submits `/append` asking for the codename. The runner waits for a pending receipt and checks the stored plan before a switch event exists. It releases the probe and expects MAPLE and two completed steps.
4. The client quits after the append completes. A fresh client receives no port or adapter argument. It uses the saved CPU binding and answers AMBER. The test checks the plan for changes and counts requests to detect replay. This sequence tests a pending append during transfer and a subsequent clean restart. Crash recovery has separate [step 25 coverage](step25.md).
5. The CPU server exits. The 35B returns through the engine HTTP adapter on the XTX and answers MAPLE. The runner checks tool IDs, archives, pins, snapshot, both binding epochs and journal coverage before applying the file once. It checks final bytes, SQLite integrity, unresolved effects and Git state. The syscall observer counts the unit test and the file replacement independently.

## Repeat

Run from the repository root with the retained binary paths in the driver. The fixture uses scripted responses and real CLI, SQLite, Git and filesystem operations. It requires local sockets and permission to trace child processes. The hardware command also needs the local GGUFs, CPU llama.cpp build and the free XTX. It uses the existing device lock, clock and kernel checks. Use only a successful run with an empty diagnostic log. Save prior local output before repeating.

```bash
mkdir -p target/step28/home
TMPDIR="$PWD/target/step28/home" python3 -B tools/harness/h00_28_demo.py --fixture >target/step28/fixture.jsonl
bash tools/harness/h00_28_xtx.sh
test ! -s target/step28/diagnostic.log
ruff check tools/harness/h00_28*.py
ruff format --check tools/harness/h00_28*.py
bash -n tools/harness/h00_28_xtx.sh
tools/lint-lines.sh
```

Qwen3.8 27B UD Q4_K_M uses CPU inference and a 4,096-token text window. Native 35B and HTTP 35B use the same Qwen4 A3B UD IQ4_XS shards with a Q8 KV cache and 65,536 positions. The demo establishes neither native 27B support nor tool execution on the text adapter. Performance and quality comparisons belong to step 29.
