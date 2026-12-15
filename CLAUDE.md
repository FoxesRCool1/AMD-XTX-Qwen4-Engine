# AMD-Engine

Own inference engine for exactly one model (Qwen4-35B-A3B, Unsloth UD-IQ4_XS, GGUF arch `qwen4exp`)
on exactly one GPU (Radeon RX 7900 XTX, gfx1100) on this machine. Rust host, hand-written GPU kernels.

- `TODO.md` is the plan. "Next task" means the first unchecked box. Tick boxes and note measured numbers there.
- `TODO-history.md` is the frozen plan up to 2026-12-07: how every subsystem was built, each measured number, what was tried and dropped. `TODO.md` cites its box numbers as "old N.N"; read that box before touching the subsystem.
- `research/00-context-and-targets.md` holds the baseline, targets, local setup and constraints. Read it at the start of a session.
- `research/01`–`04` are specs and prior art derived from reading code and web pages; nothing in them was executed. Confirm against the parity tests before relying on a formula.

## Hard rules

- Check VRAM first. Do not start a GPU workload while another model is loaded. Use `llm down` to free the card and `llm up` to restore it. Desktop activity does not block or pause GPU tests.
- Do not modify `~/llama.cpp`, the working tree of `~/strata-Qwen/repo`, or the running `qwen4-35b` llama-swap route. Read Strata upstream with `git -C ~/strata-Qwen/repo show origin/main:<path>`. `~/llama.cpp-qwen4` is the reference build; adding build targets there is fine.
- hipEngine is AGPL-3.0: ideas only, never code. llama.cpp and Strata (MIT) and hipfire (Apache-2.0) may be reused with attribution.
- A kernel is not "faster" until it matches the CPU reference and, for any number-format change, passes the KL gate.
- `sudo` needs the user's password: ask the user to run such commands with `! sudo …`.
- Keep everything under `/home`. Context sizes are 65536, 131072 or 262144: the Qwen Code route (`amd-engine` in llama-swap) serves 262144 with the tiered K/V cache (TODO T2); tests, gates and benchmarks stay at 131072 (65536 for the F16 parity configuration) unless a box says otherwise.

## Publishing

The public repository is a separate clone (`~/AMD-Engine-public`) with its own history; this repository has no
remote. "Push" means `tools/publish/publish.sh -m "summary" [--push]`: it exports HEAD without `bench/results/`
and `tools/publish/`, replaces the login name, and refuses to go on if a personal term, an e-mail address or new
desktop details are left (`tools/publish/{hard,soft}.txt`). Never copy files there by hand and never push from
here. Keep machine-specific detail (desktop programs, monitors, host and user names) out of tracked files; raw
logs belong under `bench/results/`, which stays private.
