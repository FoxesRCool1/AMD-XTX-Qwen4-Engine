<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/crimson-dark.svg">
    <img src="docs/brand/crimson-light.svg" alt="Crimson" width="420">
  </picture>
</h1>

<p align="center">
  <strong>Run Qwen4-35B-A3B on a single Radeon. Work with your code from the terminal.</strong><br>
  Up to 262,144 tokens of context on the RX 7900 XTX · Linux · Rust · Vulkan
</p>

<p align="center">
  <a href="#download">Download</a> · <a href="#quick-start">Quick start</a> ·
  <a href="docs/harness/README.md">Coding agent</a> · <a href="docs/server.md">API</a> ·
  <a href="docs/benchmarks.md">Benchmarks</a>
</p>

Ask Crimson to trace a bug across your repository, explain a test failure or draft a patch.
The experimental coding agent starts read-only. Opt into isolated edits to review a diff
before applying it. Resume a saved session or switch local models without losing the conversation.

Already have a chat client? Point it at `http://127.0.0.1:8090` for the
[OpenAI and Anthropic APIs](docs/server.md). The default model ID remains `amd-engine`.

## Performance

**332 tokens/s** median decode on a 19,505-token prompt with the default build on a
24 GB RX 7900 XTX. [See the setup, cold timings and vision results](docs/benchmarks.md).
Support for [other Radeon cards](docs/setup.md#smaller-rdna3-cards) is experimental.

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

From the directory containing `crimson`, check the configuration and start the server.

> [!WARNING]
> Save your work and free about 21.7 GiB of VRAM before the first request. A GPU reset can close your desktop session.
> Keep the server on localhost. It has no authentication and shares caches across clients.

```sh
./crimson server --print-config
./crimson server
```

In a second terminal, open the same directory and point the agent at your project.

```sh
./crimson agent chat --tui --workspace /path/to/project
```

In an empty directory with an empty session, the terminal saves generated files after completed turns. Existing projects start read-only. Use `--mode read-only` to keep any directory read-only or check `/permissions` in the terminal.

Try asking *“Where does this project validate user input, and which tests cover it?”*

[Try the terminal without a model](docs/cli-tui.md#try-it-without-a-model) ·
[Setup and troubleshooting](docs/setup.md) · [What's new](CHANGELOG.md) ·
[Contributing](CONTRIBUTING.md) · [MIT license](LICENSE) · [Credits](THIRD-PARTY-NOTICES.md)

[part1]: https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/resolve/3260a77d6f04ad2a5b227b1915b6a1d148140fad/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf?download=true
[part2]: https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/resolve/3260a77d6f04ad2a5b227b1915b6a1d148140fad/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf?download=true
