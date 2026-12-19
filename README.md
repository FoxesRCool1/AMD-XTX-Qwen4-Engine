<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/crimson-dark.svg">
    <img src="docs/brand/crimson-light.svg" alt="Crimson" width="420">
  </picture>
</h1>

<p align="center">
  <strong>Run Qwen4-35B-A3B on a single Radeon. Work with your code from the terminal.</strong><br>
  Up to 1 million tokens of context on the RX 7900 XTX (experimental) · Linux · Rust · Vulkan<br>
  Experimental support for <a href="docs/setup.md#smaller-rdna3-cards">other RDNA3 cards</a>, including the RX 7900 XT and RX 7800 XT
</p>

<p align="center">
  <a href="#performance">Performance</a> · <a href="#harness">Harness</a> ·
  <a href="#download">Download</a> · <a href="#quick-start">Quick start</a> ·
  <a href="docs/server.md">API</a> · <a href="docs/benchmarks.md">Benchmarks</a>
</p>

Crimson is a local inference engine. Run it with the built-in terminal, connect your preferred
coding harness, or call the API directly.

## Performance

<details open>
<summary><strong>Qwen4-35B-A3B</strong> · UD-IQ4_XS · Radeon RX 7900 XTX (24 GB)</summary>

| Workload | Window | Input tokens | Output tokens | Prefill | First output | Decode |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Reasoning | 128K | 407 | 512 | 3,574 tok/s | 121 ms | 311.5 tok/s |
| Copy | 128K | 1,307 | 512 | 5,244 tok/s | 257 ms | 298.6 tok/s |
| Code guide | 128K | 19,505 | 512 | 5,155 tok/s | 3.79 s | **331.9 tok/s** |
| Source code | 256K | 249,978 | 512 | 4,651 tok/s | 53.76 s | 267.6 tok/s |
| Code | 512K | 16,385 | 30–34 | **6,442 tok/s** | 2.73 s | 181.6 tok/s |
| Prose | 512K | 16,385 | 26 | **6,451 tok/s** | 2.66 s | 162.6 tok/s |
| Code | 512K | 500,000 | 68 | 5,101 tok/s | 98.18 s | 115.3 tok/s |
| Retrieval | 512K | 500,000 | 41 | 5,148 tok/s | 97.43 s | 159.2 tok/s |
| Retrieval | 1M | 1,000,000 | 41 | 3,557 tok/s | 281.53 s | 135.4 tok/s |

**128K is the default window.** The window holds both the prompt and the reply.
Prefill measures how fast Crimson reads the prompt. Decode measures how fast it writes the reply.

- **[128K and 256K](docs/benchmarks.md#how-to-read-the-results)** · An earlier build used high GPU clocks.
  Decode medians include requests with cached prompts.
- **[512K and 1M](docs/benchmarks.md#xtx-prefill-and-long-context)** · Experimental profiles used automatic
  clocks, eight expert layers in host RAM and uncached prompts. Each row with 500,000 or more
  input tokens shows one run.

Retrieval can be unreliable with [larger windows](docs/xtx-context-checks.md).
The model found **3 of 5** current records in the 1M test.

</details>

[Benchmark settings](docs/benchmarks.md) ·
[Vision results](docs/benchmarks.md#vision) ·
[Other Radeon cards (experimental)](docs/setup.md#smaller-rdna3-cards)

## Harness

The built-in coding harness is **experimental and optional**. Run `crimson` in your project
folder to open the terminal and start or reuse the local engine.

**Prefer another harness?** Run `crimson server` to start the engine on its own. Connect
your client to `http://127.0.0.1:8090` using the [OpenAI or Anthropic API](docs/server.md).
The default model ID is `amd-engine`.

<p align="center">
  <a href="docs/harness/images/crimson-terminal-en.svg"><img src="docs/harness/images/crimson-terminal-en.svg" width="100%" alt="Completed conversation with a collapsed code block, an unverified result and the follow-up answer"></a>
</p>

- **Follow long answers.** Keep the task in view as code streams, queue a follow-up and keep typing your next draft.
- **Work with files.** Start in an empty folder to save new files automatically. Existing projects open read-only. Choose isolated edits to review a diff before applying changes.
- **Check the work.** Inspect tool calls and results with `Ctrl+O`. The terminal marks output as unverified when no check has run.
- **Resume a session.** Return to a saved conversation or branch it to try a different approach.

[Terminal shortcuts](docs/cli-tui.md) · [Coding guide and permissions](docs/harness/README.md)

## Download

1. Get the [Linux x86-64 release](https://github.com/Maggus407/Crimson/releases).
   Choose the **poll** archive, verify its checksum and extract it. Keep the binaries together.
2. Download both model files into `~/Downloads/` with their original names.
   [Part 1 · 20.5 GB][part1] · [Part 2 · 11.5 GB][part2] · [Checksums and setup](docs/setup.md#get-the-model)

<details>
<summary>Build from source</summary>

Install the [build requirements](docs/setup.md#requirements), then run

```sh
git clone https://github.com/Maggus407/Crimson.git
cd Crimson
cargo build --release --locked -p server -p cli
cd target/release
```

</details>

## Quick start

From the extracted release or build directory, run `./crimson` to try the terminal there.
To use the command in any project, keep the bundle in a permanent location and link the
launcher once. Skip this step if `crimson` is already on your `PATH`.

```sh
mkdir -p "$HOME/.local/bin"
ln -s "$PWD/crimson" "$HOME/.local/bin/crimson"
```

If your shell does not include that directory, add `export PATH="$HOME/.local/bin:$PATH"`
to your shell profile and open a new terminal.

> [!WARNING]
> Save your work and free about 21.7 GiB of VRAM before the first request. A GPU reset can close your desktop session.
> Keep the server on localhost. It has no authentication and shares caches across clients.

Open your project and start the coding terminal.

```sh
cd /path/to/project
crimson
```

Crimson uses the current directory and starts a local engine on `127.0.0.1:8090` if needed.
The first chat request loads the weights into VRAM. Exit with Ctrl+D on an empty input line.
A server started by this terminal stops when you exit.

For the API alone, run `crimson server`. Leave it running to share the engine across
terminals. Each `crimson` session will reuse it and leave it running on exit.
Use `crimson server --print-config` to check model discovery and settings.

Use `/permissions` to check whether the agent can edit files. To keep even an empty directory
read-only, start a standalone server and run `crimson agent chat --tui --mode read-only`.

Try asking *“Where does this project validate user input, and which tests cover it?”*

[Try the terminal without a model](docs/cli-tui.md#try-it-without-a-model) ·
[Setup and troubleshooting](docs/setup.md) · [What's new](CHANGELOG.md) ·
[Contributing](CONTRIBUTING.md) · [MIT license](LICENSE) · [Credits](THIRD-PARTY-NOTICES.md)

[part1]: https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/resolve/3260a77d6f04ad2a5b227b1915b6a1d148140fad/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf?download=true
[part2]: https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/resolve/3260a77d6f04ad2a5b227b1915b6a1d148140fad/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf?download=true
