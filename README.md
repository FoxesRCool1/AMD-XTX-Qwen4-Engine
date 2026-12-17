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
  <a href="#performance">Performance</a> · <a href="#harness">Harness</a> ·
  <a href="#download">Download</a> · <a href="#quick-start">Quick start</a> ·
  <a href="docs/server.md">API</a> · <a href="docs/benchmarks.md">Benchmarks</a>
</p>

Crimson is a local inference engine. Run it with the built-in terminal, connect your preferred
coding harness, or call the API directly.

## Performance

**332 tokens/s** median decode on a 19,505-token prompt with the default build on a
24 GB RX 7900 XTX. [See the setup, cold timings and vision results](docs/benchmarks.md).
Support for [other Radeon cards](docs/setup.md#smaller-rdna3-cards) is experimental.

## Harness

The built-in coding harness is **experimental and optional**. Run `crimson` in your project
folder to open the terminal and start or reuse the local engine.

**Prefer another harness?** Run `crimson server` to start the engine on its own. Connect
your client to `http://127.0.0.1:8090` using the [OpenAI or Anthropic API](docs/server.md).
The default model ID is `amd-engine`.

<p align="center">
  <a href="docs/harness/images/crimson-stream-en.svg"><img src="docs/harness/images/crimson-stream-en.svg" width="49%" alt="Streaming code with the original task pinned, one queued question and an unsent draft"></a>
  <a href="docs/harness/images/crimson-terminal-en.svg"><img src="docs/harness/images/crimson-terminal-en.svg" width="49%" alt="Completed conversation with a collapsed code block, an unverified result and the follow-up answer"></a>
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
