# Serial 280 and 440 page experiment

The candidate uses one allocation of 1,315,983,360 bytes. The first 980,418,560 bytes hold the ten 90,112-position rings during decode. During prefill the same range contains K and V planes of 311,951,360 bytes each for 280 pages or 490,209,280 each for 440. The first packed indexer starts at byte 980,418,560 in both cases. Changing the page count adds no new buffer. It does not increase free memory.

Reproduce the CPU checks from the repository root.

```sh
PYTHONPATH=tools/roofline python3 -B -m unittest tools/roofline/test_kv*.py tools/roofline/test_roofline.py tools/roofline/test_controls.py tools/test_context_probe.py
for n in 499999 524288; do
    for extra in 340 0; do
        python3 -B tools/roofline/crimson_kv_sweep.py --tokens "$n" --ring 90112 --batch 8192 --slots 0 --reserve-mib "$extra" --verify
    done
done
cargo test --locked --offline --release -p engine --features kv-replay --lib
cargo build --offline --locked --release -p server --features engine/kv-sweep
```

The planner's 340 and 0 MiB are amounts withheld from the ring loan. The physical board reserve is a separate 3,072 MiB for this device. Charge BAR and device allocations to the same physical capacity and allow an additional 64 MiB for uncertainty. The local comparison uses eight host expert layers, with no BAR weights. The unmodified all-device placement exceeds the allowed budget.

Use the same local MTP weights, client and release binary for both arms. Use a single preloaded slot, Q8, spec depth 2, context 524288, hot length 90112, and eight host expert layers. Set PF_KV_BUDGET=1, PF_KV_HOST_LAYERS=8, PF_BATCH_TOK=8192, PF_MAX_TOK=2048, PF_STAGE_EXTEND=1 and PF_KV_SWEEP=pinned. Vary only PF_KV_SWEEP_PAGES between 280 and 440. Omission selects 280 for pinned mode. Unset the sweep variables to turn the experiment off.

The client warms with unrelated text, cancels an uncached request, waits for idle, then times a new request. Require zero reuse, reset state and 245 checkpoints. The 500,000 prompt IDs include one token consumed by decode. The timing denominator for prefill is 499,999. Compare the archived answer, generated IDs and MTP rounds separately for each workload. An RF result of 3/5 remains a quality failure.

Keep raw logs, identifiers, private paths and manifests in the local results directory. The accepted file lists complete pairs in acquisition order, one path per line. Pass every attempt to the evaluator, including excluded runs. Use --partial only for a progress report. Omit it for decisions and record the result of the operational review separately.

```sh
python3 -IB tools/roofline/kv_campaign.py --out "$OUT" --accepted "$ACCEPTED" "$@"
```

The ledger's blank recorded columns mean that the run did not capture command regions. Planned bytes are payload estimates. They do not measure traffic across the physical link.

## Profiles

Use the real server for all four passes. The standalone prefill test uses a different decoder, chunk limit and MTP configuration. Use the same binary for control and all profiles. The launcher writes the mode into each private manifest. Always compare the control's inputs, answers, generated IDs and MTP rounds to the endpoint campaign. Keep query output out of scored runs.

| Mode | Additional environment | Sampling |
|---|---|---|
| control | none | wall only |
| depth | PF_TRACE=1 PF_KV_TRACE=1 | one span per submission |
| groups | PF_TRACE=1 PF_KV_TRACE=1 PF_RF=span | phase boundaries within each submission |
| detail | PF_TRACE=1 PF_KV_TRACE=1 PF_RF=detail PF_RF_AT=0,245760,491520,499712 | individual commands and routing histograms at selected windows, one span elsewhere |

GPU timestamps are in the compute queue's clock domain. The driver reports a 10 ns period and 64 valid bits. A full batch spans four successive submissions, each covering a range of layers over all four chunks. A final short batch uses one submission. Use the CPU chunk span once for host throughput. CPU wait overlaps GPU execution. Readback and trace formatting are included in wall time. The two handoff spans are separate from the batches. The depth table repeats each batch's contribution in its enclosing band. Select a single view before summing.

If the profile differs from its unmarked reference by more than 3%, inspect the cause before attribution. The evaluator treats incomplete command streams, inconsistent addresses, missing histograms, duplicate events, an incorrect placement, unexpected token reuse and incomplete telemetry as errors. Keep diagnostics with warnings available. The phase labels describe recorded command ranges. Check adjacent ranges before attributing a delay to a single shader.

In detail mode the batch router stores each layer's expert IDs in wide scratch. Layer zero remains live until after all PLE reads. Save those IDs then and save each subsequent layer after the routed product. Reuse the consumed PLE input allocation for the diagnostic copies and read it only after the final host barrier and fence. The single-chunk tail uses the existing RF capture. Only per-expert counts leave the process. The brief and ordinary serving paths have no extra ID copy.

Generate local results from immutable run directories. Pass full profiles in acquisition order. Supply the RF05 evidence directory and a calibration directory with the binary and shader checksums, groups.txt, kernel.log and per-probe logs and telemetry in raw. Use the release gpu example rf_calibrate with the arithmetic, streaming, Q8, transfer and width-one dispatch probes from --list plus --list-kv. One guarded process runs each case in isolation. Keep clock policy at auto. Use the archived ISA only when shader hash, wave, specialization and driver match.

```sh
python3 -IB tools/roofline/kv_analysis.py --baseline "$BASE" --out "$OUT" "${PROFILES[@]}"
python3 -IB tools/roofline/kv_calibration.py --root "$CAL" --prior "$RF05" --baseline "$BASE" --out "$OUT"
python3 -IB tools/roofline/kv_kernels.py --out "$OUT" "${DETAIL[@]}"
```

The measured copy ceiling counts a local read plus a local write. The transfer probes count a single payload. The model uses existing RF formulas for matrix products, sparse rounds, GDN and routed products. Full expert batches run the down product in two 1,024-column slices. Each reads the activation, half of the weights and writes half the output. Only measured window samples contribute to kernel-summary.csv. A blank represents unknown work or an unavailable counter. The separate joined-gemm.csv view groups consecutive matrix products between compute barriers within one submission. Never sum this view with the individual dispatches. Timing anomalies remain visible in both views. The roof plots omit known host paths and use logical operands, with no estimate of external traffic from elapsed time.

## Variant replay and quality

Build the ignored engine test first with --no-run. Apply the same model, XTX selection, preflight and process watchdog as above to the test executable. The last replay explicitly enables the server staging configuration in the test. The pinned layer sweep bypasses ordinary staging. The recorded windows use the initial RF input, with no preceding cache hit.

```sh
unset PF_STAGE_EXTEND PF_KV_SWEEP_PAGES PF_KV_TRACE PF_TRACE PF_RF
export PF_KV_SWEEP=pinned PF_KV_HOST_LAYERS=8 PF_KV_BUDGET=1 PF_BATCH_TOK=8192 PF_MAX_TOK=2048
cargo test --release --locked --offline -p engine --features kv-replay --lib -- --exact decode::prefill::batch::sweep::variant_windows --ignored --nocapture --test-threads=1
python3 -IB tools/roofline/kv_replay.py "$RUN" --out "$OUT/replay.csv"
```

The reducer expects the raw test stream in server.log and an independent run.log ending in status=0. Save kernel.log even when empty. A watchdog stop invalidates the run. Only compare timings with a complete handoff, the same references and all three windows. A negative variant minus control median exceeding the paired MAD in magnitude and at least six wins in seven pairs is the screening rule. Recheck a positive result on an independent run before a full endpoint comparison.

Use a fresh dedicated server for each G10 sequence. Test pinned 280 and feature-disabled with speculation depth two, and a plain release at depth zero. For the latter unset PF_STAGE_EXTEND too. Clear PF_KV_SWEEP for both disabled paths. Keep the eight host layers. Apply the same watchdog to each group of Needle requests. Select subsets from the full gate suite using --only without changing the corpus. Run the independent cold checks in four fresh processes with --no-cache and the filters gate-64000-, gate-125000-const-, gate-125000-func- and gate-16000-. Keep the earlier cache-enabled 16k group separate.

```sh
python3 -IB tools/context_probe.py --port "$PORT" --tokens 32768 --max-tokens 128 --warm --edit --out "$RUN/probe.jsonl"
python3 -IB tools/needle.py --url "http://127.0.0.1:$PORT" --suite gate --no-cache --only "$SUBSET" --out "$RUN/gate.jsonl"
```

The original cached 64k Needle sequence stopped on 128 KiB of process swap. Keep that attempt outside the cold checks. On the last two cold groups the launcher checked at least 46 GiB available, 28 GiB directly free before upload and 12 GiB directly free after preload. The earlier guard requested 30 GiB directly free before upload. The loader advised away up to 18 instead of 16 GiB of already read clean data and then released the remaining unused clean cache of the upload shard after preload. Only the server used that file. No such hint was applied to the n-gram shard. Keep the 3,072 MiB desktop reserve, 64 MiB allowance, process swap check, 24 GiB host floor, disk and timeout watchdogs. No system setting was changed.
