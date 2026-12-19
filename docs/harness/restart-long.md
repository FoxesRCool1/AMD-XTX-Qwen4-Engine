# Native coding chat restart on the RX 7900 XTX

A fresh native process resumed the 506443-token tool request from disk. Across three runs per variant, median turn time was 8.639 s with two deltas, 9.545 s with only the base and 133.394 s cold. All three produced identical greedy IDs for both calls. Timings include a real local read and the final answer.

Local branch `feat/context`, parent `65eee15e994516fe01c7ded0e84783b26830438f` plus the working patch. Mesa 26.3.1-arch1.3 RADV NAVI31, Linux 7.3.6, high clocks during each guarded run. One native text slot, Q8, 524288 positions, 90112 hot, 2048 prefill chunk and batch, MTP depth 2, effort off, seed 11, temperature 0, output ceiling 128. No host expert layers. The OS page cache was left enabled across runs. The guard warms the second shard. No page cache was dropped. The n-gram table lock failed under the local memlock limit. Timings are observations on this host.

Qwen4-35B-A3B UD-IQ4_XS shard SHA-256 values in order

```text
9ac1d6d207656af457571f7acd06896f0af1a71c40cd14ea1c99d2c1d2bd1832
419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4
```

## Diagnosis

* Original native CLI (`a9b71a6a74ac`, SHA-256 prefix) refused `--experimental-context`. The server requires it at 524288. Snapshot admission independently excluded contexts above 262144. Consequently the original 500k path reached neither save nor load.
* Original 131072-context control, PIDs 928877 → 930569, both exit 0. A 34548-token prompt saved 34547 IDs in 504129624 bytes in 486 ms. The first restart request verified the file in 214 ms and rejected it with `missing_prefill_plan`. It reused 0 of 34576, with server TTFT 6751 ms. The tool-only stream had no text TTFT. The first control asked for the same file twice, so the harness reused its tool result. The second model call reused 32768 and returned the correct project and port. The final control below uses a different second file. The file was smaller than 4 GiB.
* Original writer and reader with a two-byte payload accepted 262143 and 262144 and rejected 262145 and 500000 (`InvalidInput`, `invalid_size`). The independent byte test at ten IDs accepted 4294967295 and 4294967296 and rejected 4294967297. A diagnostic build (`19f867caf272`) opened admission and logged the decoder layout with the old file checks. Prompt 501351, stored candidate 501350, payload 6419319680, total 6421325156 including 44-byte header, IDs and 32-byte digest. The ID check short-circuited before the independent byte overflow. No 500k file was published. Plan matching was unreachable. This exploratory fixture used 13500 records. The paired tests below use 13519 to leave a complete batch above 500k and a short tail.
* A Vulkan buffer has a separate 2 GiB allocation ceiling. The new path streams the existing logical host K/V mirrors and stages only device planes and settled state for tiered caches. The 16 GiB checked file cap covers the largest admitted Q8 layout. The 4 GiB host keep, 256 MiB device reserve, 4 GiB parking limit and SSD free-space check remain independent. Initially 61 GiB SSD space was available. Replacing the measured base can briefly require 12853049416 bytes for two copies, plus any existing delta files.

## Base replay calibration

Build `69746d14459a`, seed PID 960474, 502104 fresh prompt tokens, no truncation. The fixture uses `--reference` to suppress automatic reduction above 92% while preserving native cache use. The project code appears in the first message. The workspace snapshot contains a separate nine-byte file whose contents are absent from earlier messages and tool results. The generated archive SHA-256 is `c831a1a19c48a134102e922269ca4d8c52119842a98165e567ea6ef10f3b05a2`.

One generation 0 publication, 501760 IDs (245 chunks), 6426524708 bytes, SHA-256 `159521c6f4e982940fe8f518e5a37381e1cc39c9d0cc8e5c77a7f7931fe441c9`, staging 419452928 bytes, save 16756 ms. Further calls used read-only mode. The seed tail contains 343 positions before the last token and the last token itself. The first new request adds another 54 rendered tokens, giving 398 fresh positions. The tool result requires reevaluating the extended partial batch from the same boundary. The last case crosses a chunk boundary and the second request can reuse 503808.

Each row starts from a closed SQLite revision. Times in ms. TTFT measures the first streamed tool name at the harness from submission, including lazy model load and restore. The tool request emits no text. Turn time ends at completion of the answer. CLI lifetime additionally includes startup fingerprinting and shutdown.

| Added history | Disk / cold PID | Disk load | Fresh 1 / 2 | Suffix prefill 1 | Tool TTFT disk / cold | Turn disk / cold |
|---|---|---:|---:|---:|---:|---:|
| Seed only | 980463 / 1002828 | 5926 | 398 / 648 | 212 | 7835 / 129421 | 8270 / 129853 |
| Four reads | 983237 / 1001771 | 5905 | 1622 / 1872 | 540 | 8094 / 130172 | 8852 / 130913 |
| Four reads and a large log | 985909 / 987279 | 5902 | 4064 / 2266 | 1147 | 8697 / 132090 | 9513 / 132902 |

All three cold requests reused zero. Prompt hashes, generated IDs on both calls, tool name, argument hash, output and both answer values matched within each pair. The large log used the harness preview (196 of 200 lines). The proof read was complete. The last cold process logged buffer release and persisted the turn. An orchestrator restart interrupted its wrapper before exit status and RSS were recorded. Each length has one pair.

The empirical replay estimate is 100 ms plus 0.26 ms per pending token, zero at an empty suffix. It predicts 203, 522 and 1157 ms for these rows. The independent small-turn series measured 250, 325, 404 and 493 ms at 652, 957, 1265 and 1567 fresh positions. A target of 635 ms triggers at 2058 positions, just beyond the first full chunk. Only a stable, complete new batch can advance the durable prefix.

Changing the system instruction with the same tool registry produced `prefix_miss` after 0.70 ms. PID 1006655 recomputed 502235 tokens. Its second request reused 501760 in memory.

## Final build and write trace

The native executable SHA-256 was `6f6baf554260a797444bcb08863e08c77e8d49a69fde1a3a4fa9d5906723f04a`. Its checkpoint key including weights, configuration, executable, batch size and device was `35470c54f87f0f433a553763996f1399d0065f7f601d24bfb7d17848f41121cf`.

The new executable created its own seed. PID 1008172 evaluated 502104 prompt tokens from scratch and published the only base. PID 1011850 restored it, ran six single-line reads followed by a large log read and exited. Both exited 0. Of 14 model calls, 12 deferred and two wrote deltas. No call rewrote the base. Its inode, modification time and SHA-256 were unchanged through the last disk restart. The first ten estimates rose from 198.80 to 588.28 ms.

| Event | Pending | Estimated / observed prefill ms | Decision | Durable prefix | Written bytes | Export / total save ms |
|---|---:|---:|---|---:|---:|---:|
| Seed | 502104 | – / 130626 | Base | 501760 | 6426524708 | 36.3 / 10531.8 |
| Read 6 request | 1915 | 597.90 / 568 | Defer | 501760 | 0 | – |
| Read 6 result | 2186 | 668.36 / 692 | Delta 1 | 503808 | 92174420 | 4.7 / 91.8 |
| Large read request | 179 | 146.54 / 102 | Defer | 503808 | 0 | – |
| Large read result | 2578 | 770.28 / 715 | Delta 2 | 505856 | 92174420 | 15.6 / 108.0 |

The 635 ms policy is opt-in. The harness converts time to a token interval. The worker counts from the last published matching prefix on each request, so even the first request can use the verified parent. Unit tests check both sides of the threshold (2057 and 2058). One complete 2048-token chunk saves about 532 ms of estimated replay for about 100 ms of writing and 95 ms of added restore. A limit of four deltas keeps estimated extra restore near 380 ms for deltas this size. The next eligible save atomically replaces the base. Older slots can only be reused after the new parent is durable. A larger suffix can cost more. The measured chain had two deltas.

Each delta stores 2048 IDs and one relative batch end. Its key covers the engine, preceding file digest, parent boundary and depth. The parent digest transitively binds the base. New logical K/V cells contribute 24510464 bytes directly from mapped host mirrors. The command buffer copies 1441792 bytes of newly closed pooled keys from the device and 66213888 bytes of settled state from the host checkpoint slot into a 67655680-byte staging buffer. The latter state replaces the raw rings, GDN, PLE, hidden and MTP state. The rings preserve open groups. No extra tier synchronization copy was needed. The byte counts come from the export layout and recorded copy ranges. Physical bus traffic was not sampled. The payload is 92166144 bytes, plus 8276 bytes of metadata and IDs. Both saves together wrote 184348840 file bytes in 199.7 ms, excluding filesystem metadata. Total including the base was 6610873548 bytes. Restart probes wrote zero checkpoint bytes.

SHA-256 in base, delta 1, delta 2 order

```text
1b74d6b095989eeb742b0fe5f033629176cd31ad18ce1e58830fa4b3d9acdb4f
b3d8bf8b53722c4db309dad733e1473d3429cfbc10776ac7dd8e61a9ba13c06d
b6856a2c385de6e6f4ba012502599cc1285d4c7d55b64f6c34353fc87cbba12c
```

## Restart at the same closed revision

The first prompt has 506443 IDs. Generation 2 ends at 505856 of the previous 506386 input IDs. This leaves 529 positions plus the last token, then 57 positions for the preceding answer and rendered follow-up. Generation 0 has another 4096 positions to replay. All variants share the same second prompt of 506693 IDs. Its common in-memory prefix is 506468. The last matching settled cut is 505856, so the second call evaluates 837 positions. Only the first request can count as a disk hit.

| Case | Stored prefix | File bytes | First load or block | Reused / fresh | Tool and answer |
|---|---:|---:|---|---:|---|
| Original small | 34554 | 504219060 | missing_prefill_plan | 0 / 34583 | Correct after replay |
| Patched small | 32768 | 481581200 | Generation 0 | 32768 / 1815 | Correct |
| Original 500k | 0 | 0 | CLI and admission, then both file bounds in isolation | – | Unreachable |
| Base | 501760 | 6426524708 | Generation 0 | 501760 / 4683 | Exact |
| Base + 2 | 505856 | 6610873548 | Generation 2 | 505856 / 587 | Exact |
| Cold | 0 | 0 | Missing by design | 0 / 506443 | Exact |

All final runs below exited 0. For the 587 and 4683 positions the estimate was 253 and 1318 ms against 237 and 1368 ms measured median prefill. Times are in ms, in execution order. Verify is the initial streaming check, included in restore. Restore includes rereading and hashing the imported payload and activating the state. Text TTFT 2 starts at the tool-result submission. Tool TTFT starts at first submission. The full turn includes dispatch, the second submission and answer completion. Process time uses the parent clock from spawn to exit.

| Order | PID | Model | Verify | Restore | Prefill 1 | Tool TTFT | Prefill 2 | Text TTFT 2 | Turn | Process |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Base + 2 | 1012090 | 1669 | 2832 | 6242 | 238 | 8199 | 257 | 307 | 8646 | 10452 |
| Base | 1012306 | 1638 | 2745 | 6040 | 1368 | 9101 | 255 | 309 | 9545 | 11349 |
| Cold | 1012524 | 1646 | 0 | 0 | 132504 | 134204 | 256 | 309 | 134652 | 136415 |
| Cold | 1014496 | 1647 | 0 | 0 | 131060 | 132759 | 256 | 308 | 133208 | 134978 |
| Base | 1016010 | 1632 | 2754 | 6038 | 1361 | 9086 | 255 | 307 | 9531 | 11347 |
| Base + 2 | 1016207 | 1641 | 2835 | 6237 | 237 | 8165 | 278 | 337 | 8639 | 10479 |
| Base | 1016344 | 1648 | 2764 | 6067 | 1369 | 9134 | 255 | 306 | 9577 | 11396 |
| Base + 2 | 1016555 | 1631 | 2836 | 6248 | 237 | 8166 | 255 | 306 | 8609 | 10449 |
| Cold | 1016722 | 1667 | 0 | 0 | 131224 | 132942 | 256 | 307 | 133394 | 135303 |
| Median Base | – | 1638 | 2754 | 6040 | 1368 | 9101 | 255 | 307 | 9545 | 11349 |
| Median Base + 2 | – | 1641 | 2835 | 6242 | 237 | 8166 | 257 | 307 | 8639 | 10452 |
| Median Cold | – | 1647 | 0 | 0 | 131224 | 132942 | 256 | 308 | 133394 | 135303 |

Peak CLI RSS and sampled whole-card VRAM in GiB were 30.19 / 23.00 for seed and growth, 30.12 / 22.86 for Base, 30.13 / 22.86 for Base + 2, 30.11 / 22.89 for Cold. Card samples were taken every 200 ms and include the desktop.

Each restart had one new `read_range` dispatch, zero historical dispatches and one matching result before the final reply. The result covered all nine bytes. Both expected identifiers and all 26 tool-call IDs and 13 answer IDs matched the cold reference. SHA-256 values for first prompt IDs, second prompt IDs, arguments, file and two-line generated-token log follow in that order.

```text
6a778b8b07a7fee657a90d04f5fd7c91b767363f84594d72734d5e93c2536a2c
7aaf620c3fe2cb344a4b54ac59d2c91b60452ac5366e1bbc07197bf77ac085f0
5a0afd9498a41c03df158757ce99ed6de42ace8642396ef43073991963655d22
6f014fab866135af555f2d9f506b8287cc7912e70541b0ae241d7e8472810b93
cdaf783720d2711d4bd1554721d16a69976f1009e5345a2075cce0521de22590
```

## Recovery and regression checks

Removing delta 2, substituting a delta from the wrong parent and flipping a payload bit stopped the chain at `missing`, `incompatible` and `invalid_payload` respectively. PIDs 1013860, 1014114 and 1014294 all exited 0. Each reused 503808 positions from generation 1 and evaluated 2635 fresh positions in 769, 765 and 766 ms. All matched both cold token streams. The 635 ms policy estimates 785 ms here.

The release library suites passed 372 tests with 15 ignored. A separate Linux integration test killed a child during publication after a partial write and sync. The previous file and SQLite history survived. The checkpoint tests also injected storage exhaustion during replacement and reread the earlier valid file. File tests cover truncation, changed IDs, malformed batches, AMDKV001 rejection, the old 4 GiB boundary and the new 16 GiB boundary at −1, 0 and +1 byte. Both reader and writer now accept 500000 and 524287 IDs for a 524288-token decoder and reject 524288 and 524289, reserving the next token.

The separate GPU round trip passed for hot capacities of 131072 and 4096. It overwrote caches with unrelated input, restored a parent at 4101, rejected a failed child import, then applied the valid delta to 8703. The first logits matched bit for bit along with generated IDs and MTP candidates. Guard logs for the final series contained no GPU faults or resets.

The two-file 32k control (one pair per build) used a fresh workspace for each executable. Both seed prompts contained 34555 IDs. The original build (PIDs 1018627 → 1018797) saved 34554 IDs in 504219060 bytes in 490 ms and rejected the file after 211 ms with `missing_prefill_plan`. Its server TTFT was 6673 ms. This build did not expose streamed tool timing. The patched build (1019030 → 1019232) saved 32768 IDs in 481581200 bytes in 1139 ms, restored in 491 ms and evaluated 1815 new positions. Its server TTFT was 375 ms and tool TTFT was 2363 ms. Both actually read the second file. Both pairs exited 0 with matching prompt hashes, tool arguments and answer. Full turns including automatic writes took 9961 and 3947 ms respectively.

## Reproduction

Run in the branch worktree. The scripts use the existing XTX guard and the same two local GGUF shards. The guard checks the card and other servers, sets high clocks and checks the kernel log on exit. Use a fresh private destination. Only synthetic inputs and anonymized hashes belong in the repository. The test log contains reversible generated IDs.

```bash
cargo build --release --locked -p cli --features native --target-dir ../build-long
../build-long/release/crimson agent --help
cargo test --release --locked --target-dir ../build-long -p server -p engine -p agent -p artifact --features agent/native --lib
cargo test --release --locked --target-dir ../build-long -p artifact --tests
cargo clippy --locked --release --target-dir ../build-long -p server -p engine -p agent --features agent/native --lib --tests --no-deps
cargo test --release --locked --target-dir ../build-long -p engine --lib --no-run
export HARNESS_CLI=../build-long/release/crimson
bash tools/harness/restart_long.sh ../ck/repro-small control resume
bash tools/harness/restart_long.sh ../ck/repro seed grow chain:grow hit:grow cold:grow
python3 tools/harness/restart_long.py compare ../ck/repro cold chain hit
bash tools/harness/restart_long.sh ../ck/repro missing:grow wrong:grow corrupt:grow
python3 tools/harness/restart_long.py compare ../ck/repro cold missing wrong corrupt
bash tools/harness/restart_long.sh ../ck/repro cold-2:grow hit-2:grow chain-2:grow hit-3:grow chain-3:grow cold-3:grow
python3 tools/harness/restart_long.py compare ../ck/repro cold cold-2 cold-3 hit-2 hit-3 chain-2 chain-3
bash tools/harness/restart_long.sh ../ck/repro hit-seed short hit-short:short large:short hit-large:large cold-large:large cold-short:short cold-seed changed
python3 tools/harness/restart_long.py compare ../ck/repro cold-seed hit-seed
python3 tools/harness/restart_long.py compare ../ck/repro cold-short hit-short
python3 tools/harness/restart_long.py compare ../ck/repro cold-large hit-large
```

For long runs the suffix after each colon selects an already closed history. Each child receives its own copy including SQLite sidecars at the same working path. The base moves with its inode and ownership tag. The script checks inode and modification time after each read-only use. Cold cases omit all checkpoint files while leaving the native backend and model fingerprint checks enabled. The native process exits after `/context` and `/quit`. The test inspects every new request and reply in SQLite, pairs the dispatcher events and verifies the content hash of the read against the local file. It compares exact generated tokens and reports the first mismatch by call and position.

The original control used a two-process driver on a 131072-token window. The two-file variant is available as `control resume` and works with the parent executable in a separate directory. The diagnostic used the generator before enabling the write policy. For the paired runs the release executable was copied to a version-specific path before invoking the scripts. A rebuilt executable always needs its own seed.

The final measurement used `HARNESS_CLI=../ck/final-bin` and `../ck/final` as its destination. Calibration used `../ck/v2` and `../ck/test2`. For the ignored GPU check use the engine test executable printed by the no-run command. The local invocation was

```bash
HARNESS_CLI=../ck/final-bin bash tools/decision/xtx.sh native ../ck/guard-rt ../build-long/release/deps/engine-d0790018b739fddf snapshot_roundtrip --ignored --nocapture --test-threads=1
```
