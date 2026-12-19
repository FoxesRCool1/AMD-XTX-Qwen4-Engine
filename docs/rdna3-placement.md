# Experimental host placement

The server keeps zero expert layers on the host by default. Manual placement
still accepts 0 through 40. Only the routed gate, up and down matrices of a
selected trunk block move together. The GPU reads those weights directly.
Shared experts, routers, dense weights and the active draft block stay local.
The PLE table uses its existing host mapping.

`--auto-host-experts` chooses the smallest feasible count on the first successful
load. Reloads recheck that count against fresh budgets. A shortfall leaves the
model unloaded and returns HTTP 503. Restart the server to choose a new count.
An uncapped RX 7900 XTX keeps all experts on the GPU. Use a manual count to
offload deliberately, or a test cap to simulate a smaller board. Auto conflicts
with an explicit `--host-expert-layers`, even zero. A complete `--spill-order` permutation
changes which blocks are tried first. The default order is 0 through 39.
Before upload the ordinary discrete loader prices the per-seat decoder,
minimum prefill scratch, shortlist, vision buffers and allocator reserve.
Mapped buffers count once on a shared BAR. A separate BAR and host staging
keep independent budgets. Automatic chunk promotion checks live space again.
Auto, an order or a cap also enables the host RAM and optional cache planner.
No expert cache or shared KV pool is enabled. This work carries no throughput or card compatibility claim.

## Offline checks

Run in the checkout with both stock shards installed. Use fresh output names.
The CPU runner supplies synthetic heaps, including split and shared BAR. It
never needs a Vulkan device. A live snapshot replay remains a simulation.

```sh
cargo build --release --locked -p server -p benchrun
RDNA3_REQUIRE_MODEL=1 ./check.sh --locked
python3 tools/rdna3/test_matrix.py
python3 tools/rdna3/plan.py --out plans.jsonl
```

Optional `--mmproj FILE` exercises real projector geometry with Q8 and F16 KV,
one and two sequences, four context classes and both 1024 and 2048 chunks.
`--order order.json` checks the same weight bytes with measured and prefix
orders at fixed layer counts. `--snapshot FILE` adds replay at both draft
depths, uncapped and with 20 and 16 GiB ceilings.

A snapshot contains physical heap indices and unsigned byte counts. Here the
device and BAR represent the same heap. For a separate BAR provide a distinct
index and its own size, budget and usage.

```json
{
  "name": "synthetic",
  "ram": 60129542144,
  "device": {"index": 0, "size": 25769803776, "budget": 25769803776, "usage": 0},
  "bar":    {"index": 0, "size": 25769803776, "budget": 25769803776, "usage": 0},
  "host":   {"index": 1, "size": 34359738368, "budget": 34359738368, "usage": 0}
}
```

Save those fields as `heap.json` or extract the `snapshot` object from a live
plan. Pass the cap separately on replay. The planner ignores previously
computed free bytes and cap fields.

```sh
PF_MAX_TOK=1024 target/release/crimson-server --ctx 65536 --kv q8 --spec 0 \
  --auto-host-experts --vram-cap-mib 16384 --print-plan --heap-snapshot heap.json
```

Without a snapshot, `--print-plan` opens the selected device to inspect budgets
and exits before weight upload. Use it only on a checked, free card. It applies
the full planner even to an explicit zero-layer control. `--print-config` still
works offline. A valid plan exits 0. Insufficient capacity exits 2 with
`fits=false` and an error. Bad arguments or incomplete fixtures can fail before
a JSON object is available. The running server exposes its selected plan at
`data[0].meta.engine.placement` in `/v1/models` while loaded.

## Reading the plan

* Each local heap loses `max(0, size - cap)` from its uncapped budget, then
  usage is subtracted. Both operations saturate at zero. The uncapped budget
  includes the existing RADV and kernel safety checks. The plan adds 8 MiB
  of device headroom for driver overhead beyond the larger of the upload
  and serving reserves. A separate host heap keeps its own budget. Planned
  placement requires a discrete GPU and a separate host heap. The ordinary
  loader retains its existing device and shared-BAR allocation checks.
  With planned placement on split RADV heaps, the live device check
  corrects for BAR buffers also charged to the invisible heap. The credit
  cannot exceed the smaller of tracked BAR bytes and reported BAR usage.
  It requires the kernel's independent free-space bound and respects it
  before applying any diagnostic cap.
* `weights` gives logical arena bytes. `need` groups simultaneous costs by
  physical heap. A shared BAR is charged once under device. With a separate
  BAR, the embedding falls back to device when the window is too small.
  `decoder_including_kv` includes the KV and cold slots listed separately.
  `ctx` is per sequence, following the existing two-seat capacity policy.
  At spec 0 this revision omits 30 draft weights and places 881 tensors.
  Spec 2 places 911 and includes the draft shortlist.
* Host upload uses two 64 MiB staging buffers. They drain before decoder
  creation. The planner compares this phase with resident host KV, vision,
  checkpoints and the parking target. Resident host KV is mandatory. The
  planner trims parking before cutting whole checkpoint slots, down to zero
  if necessary. Tiered KV and optional caches leave 4 GiB free on the host
  heap. The running decoder enforces `buffers.cache_target` across resident
  KV, parking, checkpoints and temporary copies. The session also enforces
  `buffers.park_target` for the shelf. Both respect explicit limits.
* System RAM includes the mapped PLE file once and 4 GiB of headroom. Linux
  placement takes the smaller of MemAvailable and remaining visible cgroup
  v2 allowances under `memory.high` and `memory.max`, including ancestors.
  This conservatively counts charged pages against the limits. Measure RSS,
  page residency and the success of the optional lock independently.
* Optional cache growth, overlap during parking and additional device-resident
  vision tiles still depend on live allocation checks. A plan does not
  guarantee a cache hit. The loader rechecks before prefetch and can trim
  optional caches again. The allocator checks actual Vulkan allocation sizes
  including driver padding. Recoverable errors and cancellations use the
  same bounded VRAM retirement wait as successful unloads.
  `--vram-cap-mib` is a test ceiling for this process. It cannot emulate
  Navi32 features, bus bandwidth or load from other processes.

## Supervised hardware tests

Follow [the benchmark protocol](../bench/PROTOCOL.md). Check the Vulkan index,
PCI address, free VRAM and host RAM before each run. Keep one model process.
Stop on a device loss, hang, ring timeout or reset and preserve the kernel log.
The runner requires `--run`, Linux sysfs, `vulkaninfo`, verified stock shards,
a matching DRM card and an unused output directory. It only uses loopback.
It passes the verified PCI address to the client as `AMD_ENGINE_BENCH_PCI`
and rejects traces whose `system.pci` differs. Set this variable for standalone
measurements on a selected card. Without it the client uses the largest AMD
card. An unreadable kernel journal produces `kernel_log="unknown"` and
`fault=null` unless the worker itself reports a fault. A control needs a
confirmed clean result for a greedy comparison.
A loaded worker can migrate into GTT. The runner checks for more than
2,400 MiB of VRAM usage or at least 8 GiB of GTT usage before launch. These
are conservative diagnostics for a dedicated card. Also verify the absence
of other model workers. On Linux, if the worker remains in the same AMD
reservation wait and its DRM engine counters stay unchanged for 90 seconds,
the runner records a suspected stall and stops the variant. Hidden counters
cannot confirm progress. Continue monitoring the card and its kernel log.
Leave a stalled GPU alone until the driver state has been investigated.

Use an explicit case and profile for each variant. For example, on an authorized
7900 XT with the corresponding device and model variables set, start with

```sh
python3 tools/rdna3/hardware.py --run --case XT-04 --profile auto --phase plan \
  --device "$AMD_ENGINE_DEVICE" --card "$CARD" --model "$AMD_ENGINE_MODEL" \
  --ctx 65536 --chunk 1024 --out results/xt04-plan
```

Use `--plan-spec 2` for the draft profile. `--profile manual --layers N` fixes
the count. A profile of `stock` leaves placement alone. Use a single pinned
`--client` for both builds. Set `--server` separately. The following phases
are individual measurements and do not automatically pass a matrix case.

| Phase | Evidence |
| --- | --- |
| `upload` | Full 911-tensor checksum test with `--load-test PATH` from Cargo's release test build |
| `upload-text` | Matching 881-tensor check for spec 0, recorded separately |
| `mv-cols`, `moe-reference`, `moe-cols` | Multi-column matvec, CPU oracle with expert IDs, and multi-column MoE. Pass the matvec or moe Cargo executable via `--test-binary` |
| `window` | Use `--test-binary` with the window executable. Requires 2,400 positions, forced rejections and zero differences |
| `refuse` | Two lazy requests at 1 MiB, each requiring budget HTTP 503 and healthy unloaded status |
| `reason` | Seed 1, 64 tokens, spec 0 |
| `greedy` | reason and copy, 64 tokens each, spec 0. Use `--reference DIR` to compare exact IDs |
| `short` | copy, long and reason, cold then warm, five seeds, 512 tokens, spec 2 |
| `long80k`, `long128k`, `long250k` | One warm series each. Classify the first request with cache counters |

The worker log and per-run `matrix.jsonl` retain the variant and available
counters. Endpoint JSONL includes per-request timings, workload hashes and
summaries. Repeat A→B and B→A with fresh servers. Verify the prompt lengths,
draft counters, hashes and first differing token before comparing rates.
Keep greedy logs private. Both arms need the diagnostic token logger, which
only runs with both `--round-log` and `--test-token-log`. Builds from before
2026-12-16 take the variable `AMD_ENGINE_TEST_TOKEN_LOG` instead.
For an unmodified baseline without token logging, pass `--text-only` to
both greedy runs. This records the endpoint client's text hashes for two
complete, uncached outputs. Report this comparison separately from exact
token ID parity between instrumented builds.

The individual engine tests accept `TEST_AUTO_HOST_EXPERTS=1` or
`TEST_HOST_EXPERT_LAYERS=N`, with optional `TEST_VRAM_CAP_MIB` and
`TEST_SPILL_ORDER`. Set `KV_Q8=1 PF_F16=f16 PF_MAX_TOK=1024` for Q8 parity.
The full upload, `mv_cols`, `moe_cols`, `moe_vs_reference`, `window_vs_steps`
and `vs_llama_dump` record selected layer IDs on discrete boards. These
tests reserve no parking or checkpoint space. On an integrated GPU use
the stock parity commands without placement overrides. They use the
original loader and support the text fallback. Leave MTP weights enabled
for tests that exercise the draft block. Only use `TEST_MTP_WEIGHTS=0` for
a trunk-only control. Run the existing speculation and q91b gates separately.

To derive a candidate order from a matching completed routing trace, use

```sh
python3 tools/rdna3/order.py profile.jsonl --cols 3 --depth 64000 > order.json
python3 tools/rdna3/order.py profile.jsonl --cols 3 --depth 64000 --csv
```

Use the CSV result for `--spill-order` on the server or `--order` on the
hardware runner. Lower mean distinct expert counts come first. Recompute the
order on each device and workload. A trace from another profile can exercise
placement but cannot establish a performance benefit.
