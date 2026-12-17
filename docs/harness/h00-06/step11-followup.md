# Step 11 follow-up · Live interaction on the local XTX

16 December 2026 · [Work list](../../../todo/2026-12-16-h00.md) ·
[Evidence](../../../bench/results/H00-20261216/step11-followup/) ·
[Current 56 cases](../../../bench/results/H00-20261216/step11-followup/t24.jsonl)

**Step 11 remains open.** The updated register carries 45 scoped passes, five
open cases and six unsupported cases. The earlier [H12 and H16–H19 limits](regressions.md)
still apply. No default, permission, router or feedback setting changed.
Only the opt-in Side request boundary changed in production.

## APPEND and pin revisions

The [original decode case](../../../bench/results/H00-20261216/step11-followup/decode.jsonl)
failed again. At 4,096 input tokens and a 512-token call limit the requested
250-word answer hit the length stop. All 30 APPEND receipts matched plan
entries, the first 29 were withdrawn and no receipt caused another backend
call. The latest committed SQLite plan showed a failed parent and blocked
message 118. There was no start event and no later backend call. Running it
would violate its dependency on step 0. The [120-word control](../../../bench/results/H00-20261216/step11-followup/short.jsonl)
kept the same input length and budget. Main completed and message 118 ran
exactly once. The host fixture now checks both outcomes. The original
benchmark still exits unsuccessfully on a length cut.

[Seven revision probes per configuration](../../../bench/results/H00-20261216/step11-followup/revisions.jsonl)
use seed 11, a CLI restart and a restore between answers. The latest rendered
frame matched the expected revision, active IDs, order and text in all 28
probes, including duplicates and the empty list. Raw success still requires
an exact match, a stop and no tool calls.

| Synthetic prior replies | Default | Optional pin guide |
|---|---:|---:|
| Repeated filler | 4/7 | 5/7 |
| Short acknowledgements | 6/7 | 3/7 |

The initial, conflicting and final revoked probes repeated the filler on
the default path. Input and output hashes reproduced in a second run.
Only the copy diagnostic ignores surrounding whitespace. With short
acknowledgements the initial probe returned the fallback UNKNOWN. The
control changes history length too. It does not isolate a single causal
mechanism or justify enabling the guide.

The [separate 20-rule series](../../../bench/results/H00-20261216/step11-followup/oracle.jsonl)
restores one checkpoint before each answer and tests five successive
compactions. Each cell has 20 attempts. The size is the calibrated original
prompt. The individual probe lengths are recorded separately.

| Size | Before | 1 | 2 | 3 | 4 | 5 | Exact |
|---|---:|---:|---:|---:|---:|---:|---:|
| 4,096 | 20 | 18 | 12 | 20 | 20 | 19 | 109/120 |
| 32,768 | 20 | 20 | 20 | 20 | 20 | 20 | 120/120 |
| 131,072 | 19 | 12 | 17 | 17 | 19 | 19 | 103/120 |

All 360 prompts contained the expected rules. Of 28 misses, 14 were
inexact stopped replies, 12 hit the length cap and two requested tools.
The observer rejected the tool calls before dispatch. No retries, answer
repair or fixture answers count toward the 332 exact results.

## GPU cases

[Worker records](../../../bench/results/H00-20261216/step11-followup/guards.jsonl)
identify builds and settings. The instrumented server came from a disposable
copy. Its [test patch](../../../tools/harness/h20_fence.patch) holds the host
after a successful Vulkan queue submission and before polling the real
fence. The wait is bounded to 15 seconds. The driver and GPU receive no
artificial stall. A test timeout fails the observation. Budget refusal
uses the real allocator with raised headroom, without exhausting the device.

| Case | Observation and scope |
|---|---|
| E02 | [Native decoder](../../../bench/results/H00-20261216/step11-followup/native.jsonl) forced the first of two MTP drafts to miss. At the first legal handoff after verification, the committed position was correct. At fork 4,096 the private logits matched the independent reference exactly for eight steps. Main tokens and acceptance counts matched the forced solo run. |
| E04 | The CLI published a real compaction with scripted tool replies and sizing. The test mirrored its old, private and compacted requests to the GPU. Replacement Main was admitted while Side held its lease. The single worker serialized reuse. The private answer matched a cold run, three pages returned and the appended step started once. |
| E12 | On the busy single slot, the third growth request failed after two successful expansions. One failed request, no content delta, five pages returned and 96 unchanged Main tokens. The native aligned case returned four pages and resumed with zero logit error. |
| E14 · F48 | [Before](../../../bench/results/H00-20261216/step11-followup/before.jsonl), a 65,521-token prompt requesting 16 tokens in a 65,536 window was admitted with only 15 available. [After](../../../bench/results/H00-20261216/step11-followup/after.jsonl), HTTP 400 before dispatch. The [128K run](../../../bench/results/H00-20261216/step11-followup/saturated.jsonl) checks the exact fit, an extra position, a full or oversized prompt, recovery and an oversized Side turn with Main itself full. The HTTP regression checks all three output aliases and retains ordinary Main behavior. |
| E16 | A real PTY resized from 156×42 to 118×35 with two streams. A cursor edit after a combining mark and before the final letter survived. The multiline UTF-8 paste arrived exactly once in the second private request. |
| E17 | After visible Side text, closing the PTY master caused SIGHUP. The Side socket closed before fence observation. Both streams disconnected, two pages returned, device bytes and buffers matched and no jobs remained. |
| E24 | During a stopped sandbox test the [free answer](../../../bench/results/H00-20261216/step11-followup/pending.jsonl) explicitly lacked evidence of a pass. The follow-up returned PENDING before the check resumed. One observed pair only. |

[Instrumented results](../../../bench/results/H00-20261216/step11-followup/fence.jsonl)
include the final successful repeat. An earlier observer looked up the
disconnect counter in the release fields alone and raised KeyError after
emitting the complete record. The corrected observer includes the metrics
delta. The failed observation is excluded from the pass count.

## Remaining combinations

* E26 combined third-growth refusal, a delayed fence observation and a
  closing HTTP client before usage. Five pages returned and Main replay
  matched. There is no typed feedback frame to interrupt.
* E27 showed two pages released and unchanged tracked memory before the
  follow-up used the prior exchange from RAM. A pending review cannot be exercised.
* E28 and E35 still lack the positive review and validated reference paths.
* E36 completed [100 short questions](../../../bench/results/H00-20261216/step11-followup/questions.jsonl)
  at 128K after five warmups. Every answer released three pages, returning
  to 21,735,959,552 tracked device bytes and 37 buffers. No worker children
  were observed at the sampling points. RSS grew by 409,600 bytes from
  first to last. Main replay matched with 131,071 cached tokens. The paired
  feedback arm is unavailable. These are direct worker calls.
* E19 and E30–E34 remain unsupported. No automatic transfer is enabled.

## Repeat

Use the repository root, offline inputs and the local XTX preflight from
[the protocol](../../../bench/PROTOCOL.md). Use a new private output folder
per guard. The server guard reads the model under the original home directory,
so isolate the CLI home inside its child. Run these invocations sequentially.
The [host checks](../../../bench/results/H00-20261216/step11-followup/host.jsonl)
also include the oversized pin fixture and the blocked APPEND regression.

```bash
set -eu
umask 077
cargo build --offline --locked --release -p cli -p server -p engine \
  --bin crimson --bin crimson-server --example h20_logits
export KV_HOT=65536 PF_MAX_TOK=1024 AMD_H20_SIDE=1
base=$(mktemp -d "$PWD/target/step11.XXXXXXXX")
server=target/release/crimson-server
rev=$(git rev-parse HEAD)
HARNESS_CLI=target/release/examples/h20_logits bash tools/decision/xtx.sh \
  native "$base/native" target/release/examples/h20_logits --pressure --reject

run_h20_case() {
  local name=$1 ctx=$2
  shift 2
  mkdir "$base/$name"
  TMPDIR="$base/$name" DECISION_CTX="$ctx" bash tools/decision/xtx.sh \
    "$server" "$base/$name" bash -c '
      export HOME="$TMPDIR/home" AMD_H20_LIVE=rules
      mkdir "$HOME"
      export AMD_AGENT_HOME="$HOME/agent" XDG_CONFIG_HOME="$HOME/config"
      export XDG_CACHE_HOME="$HOME/cache" XDG_DATA_HOME="$HOME/data"
      exec "$@"
    ' -- "$@" >"$base/$name/results.jsonl"
}
run_h20_case full 131072 python3 -B tools/harness/h20_bounds.py --port 18971 --full 131072
run_h20_case pending 262144 python3 -B tools/harness/h20_pending.py --port 18971 --log "$base/pending/server.log"
run_h20_case short 262144 python3 -B tools/harness/h20_append.py --port 18971 \
  --revision "$rev" --loads decode --sizes 4096 --words 120
run_h20_case questions 262144 bash -c 'python3 -B tools/harness/h20_stress.py \
  --questions --size 131072 --spec 2 --port 18971 --revision "$1" \
  --pid "$DECISION_SERVER_PID" --log "$TMPDIR/server.log" \
  --vram /sys/class/drm/card1/device/mem_info_vram_used' -- "$rev"

# Build only the disposable server with test hooks.
mkdir "$base/instrument"
git archive HEAD crates kernels data/draft_vocab.u32 Cargo.toml Cargo.lock rust-toolchain.toml \
  | tar -x -C "$base/instrument"
(cd "$base/instrument" && patch -p1 < "$OLDPWD/tools/harness/h20_fence.patch" &&
  cargo build --offline --locked --release -p server --bin crimson-server)
server="$base/instrument/target/release/crimson-server"
run_h20_case fence 131072 python3 -B tools/harness/h20_fence.py --port 18971 \
  occupied disconnect compact editor hangup
server=target/release/crimson-server
```

The following commands are **independent failing probes**. Run each with the
function above. Use a fresh name for each variant. For the control, add
`--neutral-history`. Set `AMD_H20_PIN_GUIDE=1` for the two guide variants.
The strict series continues after individual misses and exits nonzero.

```bash
run_h20_case decode 262144 python3 -B tools/harness/h20_append.py --port 18971 \
  --revision "$rev" --loads decode --sizes 4096
run_h20_case pins 262144 python3 -B tools/harness/h20_revisions.py --port 18971
run_h20_case oracle 262144 python3 -B tools/harness/h20_oracle.py --port 18971 \
  --sizes 4096 32768 131072
```
