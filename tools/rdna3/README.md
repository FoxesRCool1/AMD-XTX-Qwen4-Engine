# Voluntary hardware checks

See [placement and matrix tests](../../docs/rdna3-placement.md) for the offline
admission suite, measured layer orders and the explicit single-case hardware runner.

Run from the checkout, with Python 3.11+, the Vulkan SDK, Rust and the **existing updated UD-IQ4_XS pair**. No downloads or uploads are part of the probe. Only use a free, locally supervised test GPU. Follow the project safety procedure, monitor free RAM and heap headroom and stop on a driver fault, ring timeout, reset or impending exhaustion. Never repeat a device loss. Leave clocks alone. Keep each server private to this client.

## One fresh worker per measurement

Choose the Vulkan device explicitly with `--list-devices`. Use a separate target directory. These examples use a POSIX shell and a single operator-chosen port. Set `AMD_ENGINE_MODEL` to shard one and `PLE` to shard two in both shells. Run the server in terminal one and the client in terminal two. Save the build revision and any local patch. Keep the two binaries from these builds separate.

```sh
cargo build --locked --release --target-dir target/profile -p server --features transfer-profile
bin=target/profile/release/amd-engine-server
"$bin" --list-devices
export AMD_ENGINE_GPU_REPORT=1 PF_TRACE=1 PF_MAX_TOK=512
# Set AMD_ENGINE_NO_WMMA=1 before startup for Windows or unverified cooperative paths.
"$bin" --device "$DEVICE" --host 127.0.0.1 --port 18763 --hash-weights --preload \
  --ctx 131072 --kv q8 --seqs 1 --spec 2 --host-cache-budget 12 2> one.server
```

```sh
python3 tools/rdna3/probe.py --port 18763 --length 8192 --warm > one.out
python3 tools/rdna3/manifest.py one.server --profile one --binary target/profile/release/amd-engine-server \
  --shards "$AMD_ENGINE_MODEL" "$PLE" --link "$LINK" --device "/sys/class/drm/$CARD/device" > one.json
python3 tools/rdna3/export.py one.out > one.csv
```

The client expects a fresh server. Wait for the loaded message before starting it. Stop only that worker with Ctrl+C after the run. The exporter expects UTF-8 logs. The manifest's `--device` argument is optional on systems without sysfs. Record the negotiated speed and width under load, the port, cable, tunnel and enclosure model separately. The client checks byte accounting, budgets, event totals and response equality. Any missing code fails a full recall check. A truncated three-token edge check tests placement only.

On Windows use a Developer Command Prompt with the SDK installed. Use `set AMD_ENGINE_NO_WMMA=1`, `set AMD_ENGINE_GPU_REPORT=1`, `set PF_TRACE=1`, `set PF_MAX_TOK=512` and the same Cargo command. Start with e.g.
```bat
target\profile\release\amd-engine-server.exe --device 0 --host 127.0.0.1 --port 18763 --hash-weights --preload --ctx 131072 --kv q8 --seqs 1 --spec 2 --host-cache-budget 12 2> one.server
```
Replace device 0 with the correct index. Use the same Python commands, changing the binary suffix, using `"%AMD_ENGINE_MODEL%" "%PLE%"` as the two paths and omitting sysfs. Run `cargo test --locked -p gguf --lib positioned` and `cargo test --locked -p model --release --test ple_cache -- --include-ignored --nocapture`. Test two full start, POST /unload and reload cycles on localhost, confirming the same shard hashes and output. Windows PLE pass zero uses whatever pages the OS provides. Record actual hard faults with the OS profiler, without flushing caches.

## Profiles

* For the 8060S first collect **one**, then repeat as **two** with `--seqs 2` only if one is safe. Confirm the effective per-seat context, memory plan and device type. No CPU/GPU capacity sum. Retain the refusal if preflight fails. Use `--ctx 65536` as a separate smaller profile. Keep the native shortlist and margin policy. IQ3-specific knobs from the fork have no equivalent for this model.
* For sustained use repeat the probe on a fresh worker with `--cycles 20`. Record external memory bandwidth counters, minimum available RAM, peak shared GPU memory, desktop frame times, driver errors and temperature. Repeat without `--features transfer-profile` in another target for undisturbed timings. Record throughput with the same prompts across both seats. Use the existing pressure and chaos clients for concurrency, with their documented server configurations.
* For PCIe and USB4 run **one**, **host** (add `--host-expert-layers 1`) and **tier** (set `KV_HOT=4096` on the original one-slot profile). Restore the environment each time. Use the same physical GPU, driver, CPU, context, prompt, output hashes and cache policy on each link. Repeat each arm at least seven times before drawing conclusions. Short windows, transfers and cache events are reported separately. An external link analyzer or vendor traffic counters are needed for physical link bytes.
* For parking use `--ctx 262144 --kv-hot 106496 --park-budget 4 --host-cache-budget 12`. Run `--length 106495 --edge`, then 106496 and 106497 in fresh processes. Omit `--edge` for 157000, 190000, 211000 and 223000. Use only supported limits. The client generates synthetic data locally and counts the rendered template before sending it.

Return the manifest, client JSONL, CSV, driver version and any failure with the first affected case. Review server logs for private paths before sharing. Do not send model files or private prompts. The tool never contacts a remote endpoint.

## Windows reload check

Use a separate worker for reloads. Transfer export assumes a single model load. After setting
`AMD_ENGINE_NO_WMMA=1` and choosing the test device, run the text parity checks one at a time
from the Developer Command Prompt. Replace 0 with the correct device index. Keep the two installed files fixed.

```bat
set AMD_ENGINE_NO_WMMA=1
set AMD_ENGINE_DEVICE=0
set AMD_ENGINE_GPU_REPORT=1
set WIN_N=2400
set KV_Q8=1
cargo test --locked --release -p engine --test gemm -- tile_edges --ignored --exact --nocapture
cargo test --locked --release -p engine --test gemm -- gemm_vs_reference --ignored --exact --nocapture
cargo test --locked --release -p engine --test window -- window_vs_steps --ignored --exact --nocapture
cargo test --locked --release -p engine --test spec_parity -- greedy_depths --ignored --exact --nocapture
```

With a fresh dedicated loopback server running at the example port, use PowerShell in a second
terminal for the sequence below. Recheck available memory after each unload. A response
confirms worker teardown and driver accounting may lag. Only proceed while headroom permits.

```powershell
$origin = 'http://127.0.0.1:18763'
$payload = @{
  model = 'amd-engine'
  messages = @(@{ role = 'user'; content = 'Return just the number 4271.' })
  chat_template_kwargs = @{ enable_thinking = $false }
  temperature = 0
  seed = 1
  max_tokens = 16
} | ConvertTo-Json -Depth 4
function Invoke-RdnaTextCheck {
  $reply = Invoke-RestMethod -Method Post -Uri "$origin/v1/chat/completions" -ContentType 'application/json' -Body $payload
  if (!$reply.choices[0].message.content) { throw 'Empty response' }
  $reply.choices[0].message.content
}
$initial = Invoke-RdnaTextCheck
# Run these three lines once per cycle, twice in total.
if (!(Invoke-RestMethod -Method Post -Uri "$origin/unload").ok) { throw 'Unload failed' }
# Check driver memory and fault logs here before each reload.
if ((Invoke-RdnaTextCheck) -cne $initial) { throw 'Response changed' }
```

Save the output of `Get-FileHash -Algorithm SHA256 $env:AMD_ENGINE_MODEL,$env:PLE`
before and after. Share hashes only. Record each worker's driver ID, prefill selection and
both load results. Never retry a device loss.
