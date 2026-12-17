<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/crimson-dark.svg">
    <img src="docs/brand/crimson-light.svg" alt="Crimson" width="420">
  </picture>
</h1>

<p align="center">
  <strong>Run Qwen4-35B-A3B locally on AMD Radeon GPUs.</strong>
</p>

<p align="center">
  Up to 262,144 tokens of context on a single RX 7900 XTX (24 GB).<br>
  Support for other Radeon GPUs is experimental. See <a href="research/2026-12-12-prefill-r9700.md">R9700 results</a> and <a href="docs/setup.md#smaller-rdna3-cards">RDNA 3 setup</a>.<br>
  Built in Rust with Vulkan on Linux. Supports OpenAI and Anthropic chat APIs.
</p>

<p align="center">
  <a href="#download">Download</a> ·
  <strong><a href="#quick-start">Quick start</a></strong> ·
  <a href="docs/setup.md">Hardware &amp; setup</a> ·
  <a href="docs/server.md">API</a> ·
  <a href="#performance">Performance</a> ·
  <a href="#guides">Guides</a>
</p>

Try the [opt-in agent terminal](docs/cli-tui.md) with a local replay or a running server. See the [CLI test report](docs/cli-tui-report.md) for measured limits. The [backend contract](docs/cli-backend-contract.md) and [integration checklist](docs/cli-integration-pending.md) describe the worker dependencies.

## Performance

RX 7900 XTX · F16 prefill with 2,048-token chunks · December 12, 2026 · [Benchmark settings and results](docs/benchmarks.md)

The server selects 2,048 tokens on this card when F16 prefill fits in memory.
Otherwise it uses 1,024 unless you set `PF_MAX_TOK`.

| Text prompt | Cold prefill | First token | Default decode | Sparse decode¹ |
| --- | ---: | ---: | ---: | ---: |
| Copy · 1,307 tokens | 5,244 tok/s | 257 ms | 298.6 tok/s | **306.4 tok/s** |
| Long · 19,505 tokens | 5,155 tok/s | 3.79 s | 331.9 tok/s | **338.5 tok/s** |
| Reasoning · 407 tokens | 3,574 tok/s | 121 ms | 311.5 tok/s | **319.7 tok/s** |
| 250K · 249,978 tokens | 4,651 tok/s | 53.76 s | 267.6 tok/s | **271.3 tok/s** |

Medians, except for one cold 250K request. Cold timings use the default build. Decode includes cache hits.

¹ [Sparse decode](docs/benchmarks.md#how-to-read-the-results) is opt-in because it slowed cold prefill with vision enabled.

- **[Vision](docs/benchmarks.md#vision)** · With `--mmproj FILE`, the engine took **377 ms** to produce the first token for a 768 × 768 image, including **152 ms** to encode it. A cached repeat took **10 ms**.
- **[Subagents](docs/benchmarks.md#subagents)** · Experimental `--seqs 2` lets two cached text requests run together. In a 262K-context test, a 250K-token parent and a 180K-token subagent each resumed with **one prompt token** left to process. Image requests run alone.

## Download

1. Clone the engine.

   ```sh
   git clone https://github.com/Maggus407/Crimson.git
   cd Crimson
   ```

2. Download **both** Unsloth `UD-IQ4_XS` files. Keep them together with their original filenames.
   You can leave them in `~/Downloads/` or create a `models/` directory in the checkout.
   **Already have both files?** You can skip the download and keep them where they are.

   [Part 1 · 20.5 GB][part1] · [Part 2 · 11.5 GB][part2] · [Terminal download and SHA-256 checks](docs/setup.md#get-the-model)

### Where the engine looks

The server and CLI use the first matching **Part 1** file in this order and look for **Part 2** beside it.

1. `./models/` in the directory where you run the command
2. `models/` in the checkout used to build the binary
3. `$XDG_DATA_HOME/amd-engine/` (usually `~/.local/share/amd-engine/`)
4. `~/Downloads/`

For any other folder, or to choose between multiple copies, set `AMD_ENGINE_MODEL` to the **Part 1 file**
before running the quick start. Replace `/path/to` with your directory.

```sh
export AMD_ENGINE_MODEL="/path/to/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"
```

For one command, `--model FILE` takes priority over `AMD_ENGINE_MODEL`. Either setting skips the automatic search.

## Quick start

Use Linux with Mesa RADV, the Vulkan loader, `rustup` and `glslangValidator` 16.6 or newer.
[Check the requirements](docs/setup.md#requirements) before building.

```sh
cargo build --release --locked -p server -p cli
target/release/amd-engine info
target/release/amd-engine-server --print-config
```

The server detects a compatible pair in `models/` and applies the measured settings.
`--print-config` previews them without opening the GPU. Each flag overrides its own setting.
See [model selection](docs/setup.md#model-selection) if you have several files.

> [!WARNING]
> Save your work and free about 21.7 GiB of VRAM before the first request. A GPU reset can close your desktop session.
> Keep the server on localhost. It has no authentication and shares caches across clients.

```sh
target/release/amd-engine-server
```

Send a request from another terminal. The first request loads the model.

```sh
curl http://127.0.0.1:8090/v1/chat/completions -H 'Content-Type: application/json' -d '{
  "model": "amd-engine",
  "messages": [{"role": "user", "content": "Write a haiku about VRAM."}],
  "chat_template_kwargs": {"enable_thinking": false},
  "max_tokens": 128
}'
```

## Guides

- [Coding harness](docs/harness/README.md) · [Development results and open checks](docs/harness/progress.md)
- [Setup and troubleshooting](docs/setup.md) · [Smaller RDNA3 cards](docs/setup.md#smaller-rdna3-cards)
- [Server options and APIs](docs/server.md) · [Multi-agent cache](docs/server.md#sizing-the-multi-agent-cache) · [Qwen Code](docs/server.md#qwen-code)
- [Benchmarks and tests](docs/benchmarks.md) · [250K retrieval](docs/benchmarks.md#long-context-retrieval) · [Contributing](CONTRIBUTING.md)

[MIT licence](LICENSE) · [Third-party notices and credits](THIRD-PARTY-NOTICES.md)

[part1]: https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/resolve/3260a77d6f04ad2a5b227b1915b6a1d148140fad/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf?download=true
[part2]: https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/resolve/3260a77d6f04ad2a5b227b1915b6a1d148140fad/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf?download=true
