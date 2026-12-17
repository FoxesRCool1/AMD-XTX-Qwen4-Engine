# Agent terminal

In an interactive Linux terminal, run `crimson` from your project directory. See the [one-time setup](../README.md#quick-start) to put the launcher on your path. Keep `crimson-server` beside the actual executable.

The bare command opens the current directory's default session. It checks for a compatible engine at `127.0.0.1:8090`. If the port is free, Crimson starts its own loopback server and stops it when you leave the terminal. The model loads on the first chat request. An incompatible listener produces a startup error. Use `crimson server` to run a standalone engine that stays up across sessions.

Explicit `crimson agent chat` keeps the line interface and `crimson agent chat --tui` uses an existing server. Calling `crimson` without a terminal prints usage and starts no server.

## Try it without a model

```bash
cargo build --locked --release -p cli
demo=$(mktemp -d)
mkdir "$demo/project"
AMD_AGENT_HOME="$demo/state" target/release/crimson agent chat --tui \
  --workspace "$demo/project" --replay tools/cli/replay.json
```

Type a draft, press F5, choose **Effort low** with the arrows and press Enter. The draft stays in the input. Send it with Enter. This fixture has one reply. Replay sizes are byte estimates. Press Ctrl+D with an empty input to leave.

For a repeatable streaming session, use [recording.json](../tools/cli/recording.json) as the replay file and type `demo`. F7 will show the recorded 247.0 decode tokens/s, 110.0 rounds/s and 114.9 end-to-end tokens/s. This script ends after one exchange. A missing reply or unexpected message produces an error. Read the [adapter contract](cli-backend-contract.md) and [integration checklist](cli-integration-pending.md) for the accepted formats and outstanding worker capabilities.

## Use a running server

Start with the [server setup guide](setup.md). The following uses an existing loopback worker with no model launch.

```bash
target/release/crimson agent chat --tui --workspace . --session daily --port 8090
```

Choose the workspace and endpoint deliberately. Prompts can include workspace text, selected skill contents, attachments and tool output. A forwarded port sends that data to the other machine. Keep private materials on a private local backend. The test scripts use synthetic projects.

- **Starting in an empty directory** with an empty session snapshot enables `write_file` and `apply_patch` in the interactive TUI. After a completed coding turn, Crimson saves new root-level files and reports each saved path. Later turns in the same open TUI can update those files if their versions still match. An interrupted turn leaves its edits in the snapshot. A save conflict leaves the other version on disk. Inspect `/diff` to see the session changes.
- Any directory entry, including a hidden file or subdirectory, counts as a nonempty workspace. Nonempty projects, pipes and scripts still start read-only. Switching sessions or branches ends automatic saving. Use `--mode read-only` to disable edits even in an empty project, or `--mode isolated-edit --edit-handles` to keep edits isolated until explicit apply. Use `/permissions` to check the current mode.
- Add `--mode isolated-edit --check python` for checked edits and Swarm. Python checks require the existing Linux sandbox. See [the harness guide](harness/README.md).
- With `--edit-handles` in isolated-edit mode, `write_file` can replace an existing file only after one complete `read_range` in the current turn. The default range is 100 lines, with at most 200 lines and a 4096-byte numbered preview. With `--repo-tools`, the page limit is 16 KiB including line numbers. Use `apply_patch` for an exact edit when the preview is partial. Redirect `agent diff` to a file to keep original line endings.
- `--backend native` starts the existing in-process engine and needs compatible local files and a build with `--features cli/native`. Follow the GPU checks before starting it. Use a dedicated slot. Do not start it alongside another loaded worker.
- Use `--plain` to force line mode. Pipes and `--json` also disable terminal control. `--json` emits one schema 1 result per input. `--events` adds ordered request, public text, usage, tool and terminal result or error rows. Host-only commands can have a null request. Sequence numbers are per process.
- `--offline` limits the agent to direct status in non-Git workspaces. Without it the client still connects to 127.0.0.1 only. [Both offline options](setup.md#offline-operation-and-storage). Use replay for interactive model-free development.
- Session stores default to `~/.local/state/amd-engine`. Set `AMD_AGENT_HOME` to an absolute private directory outside the project. Files, prompts, tool messages and results in that directory can be sensitive. Input drafts are memory-only unless sent to an editor.

## Reading a conversation

Your messages have a full-width background and a YOU label. In follow mode a long answer keeps the current task at the top. Page Up releases it and End returns to the latest output. Side replies have their own label. On truecolor terminals at least 72 columns wide and 18 rows tall, the header shows the workspace and engine state. User cards show the local time of entry when available. Code blocks show their language, line numbers and basic syntax colors. Once you start a new task, long, completed code blocks from earlier turns collapse to the last three lines. Page Up expands the history, including startup notices. End restores follow mode. Use `/copy` for the original answer.

For the dark theme with red accents, use a truecolor terminal with `COLORTERM=truecolor` and leave `NO_COLOR` unset. A nonempty `NO_COLOR` selects monochrome. Smaller terminals, high contrast and ASCII mode use the compact layout.

The line above the editor shows the latest waiting input and queue count. Open `/queue` for the list. In live mode SENT means delivery is still awaiting a routing decision. A saved correction has a separate pending label until applied. Recover refused input with Up. Use `/withdraw STEP` for a pending live step.

## Find an action

| Key or command | What happens |
| --- | --- |
| Ctrl+P | Search actions, aliases and command names. Recent actions move up. Disabled entries show a reason. |
| F2 | List sessions for this project. Use `/new NAME`, `/rename TITLE`, `/session NAME` and `/sessions FILTER`. The title leaves the storage ID unchanged. |
| F3 | Inspect the last prompt. Use `/context results` to omit a selected tool output from future requests. |
| F4 | Inspect roles, last activity, token counts and workflow evidence. Select an observed role to read its public output. Use `/swarm TASK` for a single reviewed fix. |
| F5 or `/engine` | Use Left and Right for General, Performance, Agents, Context and Tools. Arrows select a row. Enter opens or applies it. Bracketed reasons identify disabled controls. Ctrl+5 needs an explicit terminal key event. |
| F6 | Choose a skill or inspect MCP servers and load individual schemas. |
| F7 or `/status` | Read the last completion, relative decode trend, prompt and timing counters, acceptance and reuse meters and proof at open. Missing measurements show a dash. |
| Tab or Shift+Tab | Complete commands and `@path` from the filtered project snapshot, or move menu selection. |
| Ctrl+J or Shift+Enter | Insert a newline. Some terminals send ordinary Enter for Shift+Enter. Paste never submits by itself. |
| Ctrl+E | Edit a temporary private file using VISUAL or EDITOR. Set an absolute executable path or a name such as `vim` on PATH, without shell arguments. |
| Up, Down, Ctrl+R, Ctrl+Z | Browse submitted lines, move back to the draft, search history, or undo draft edits. |
| Page Up, Page Down, End | Read history, keep the current position through resize, return to follow mode. |
| Ctrl+O, `/copy` | Select a recent result with Enter to expand its captured output, or show the last answer for terminal selection. |
| Enter during a run | Queue up to 32 waiting tasks. Open `/queue` to edit with Enter, remove with Delete or move with Left and Right. With a draft, use Ctrl+P and search for Queue. |
| Alt+Enter | Put a text correction first and stop the active turn only if the correction fits. Slash commands stay in the draft until you press Enter. Already completed effects remain in the session. |
| Esc, Ctrl+C | Close the focused menu with Esc. Otherwise Esc stops the run. Ctrl+C interrupts a run even from a panel. An idle draft is retained. |

When the queue is full, a refused task stays in the input line. You can still open the queue, search history and stop the active turn. The next task waits until you close the queue. If a confirmation needs room, remove an entry, close the queue with Esc and confirm the preview again. Esc in the preview cancels it.

Copy [the preferences example](../configs/cli/tui.json) into the user-owned `~/.amd-engine/tui.json` if desired. A symlink can point to a user-owned preferences file. The example maps F8 to F5 and Ctrl+K to Ctrl+P. Keys map physical input to the existing shortcut. Esc, Ctrl+C and ordinary text input are reserved. Remaps appear in `/help`. Use `NO_COLOR=1`, `--ascii`, or the high contrast preference. The hide list accepts `path`, `git`, `slots`, `model`, `effort`, `context`, `decode`, `hint` and `probe`. Unknown fields stop startup and leave the file intact. Git ref checks run at most once per five seconds. Tracked line counts require `--trust-project` because Git filters may execute project code.

## Settings and evidence

```text
/engine capabilities
/engine plan effort=low context=64k output=4096 temperature=0.5
/engine confirm ID
/engine undo
/profile coding context=64k
/status
```

Use the returned ID. Context is a next-request cap within worker capacity. It reserves no new device memory. A smaller cap needing reduction returns a preview. A confirmed compaction archives the source and checks the new prompt. Use `/snapshot` before an experiment. `/restore ID` appends a restoration to the current branch. To keep the current head untouched, run `/fork NAME` first and restore on that new branch. `/compact`, `/pin TEXT`, `/unpin TEXT` and `/clear` affect prompt history. Clear preserves files, pins, test records and previous revisions.

The terminal retries a failed HTTP connection while idle, after 2, 4 and 8 seconds and then every 15, and within 2 seconds of a key. `/engine` shows session values and cached capabilities. `/engine refresh` asks the server again. The baseline server confirms template rendering only. Settings are requests for future calls. Full option readback requires the optional advertised preview contract. Missing or inconsistent advertised readback rejects the change. The generation budget and room in the actual prompt may further limit output. Settings last until session switch or process exit. `/profile` lists editable targets. Auto delegation requires an explicit request. `/model` uses normal local discovery without downloading or replacing the worker. Use `/sleep` and `/wake` only with a private native worker.

The footer shows the last metadata probe. Use `/engine refresh` after a load or failure.
The probe reads the model listing and health without a generation. “Ready” means the
terminal accepts input. F7 shows the last completion separately. A dash means no
measurement is available. The next request can use different options from the last
completion. `/engine` keeps the last successful preview under `last_preview`, with
null readback when only the template was accepted. Enter each setting once per change.

Try “Welche Einstellungen sind aktiv?”, “Mach 64k und Effort low.” or “Setz den Kontext runter.” The deterministic commands use a small phrase list. `--control-tools` lets a model inspect or propose changes. Only a separate user confirmation applies its proposal. If a panel is open at the end of a turn, close it to review the proposal. The tool group is absent from role and task-pipe prompts.

Use `/plan TASK` or `/review TASK` for a read-only turn. `/diff` compares the isolated tree with the initial snapshot. `/undo` previews an inverse edit and returns a key tied to the current head. Changed checkout files can block undo. In isolated-edit mode, use a separate `agent apply` command for each file. `/btw Hast du das getestet?` reads evidence during a run. With [H20 Side](harness/h20.md), a model-backed question can run from a shared checkpoint. Without a usable checkpoint it waits for the main job to finish. “Teste nochmal” starts the configured check. A historical check cannot certify the current branch.

Attach a snapshot file with `/attach @file with spaces.txt` or supply an explicit local path with `/attach FILE`. Inspect with `/attachments` and remove with `/detach ID`. Text, PDF, DOCX and supported images use the existing bounded attachment path. PDF and DOCX require the sandbox and parser tools. Images require a projector. No OCR or system clipboard reader is included.

The branch and the changed lines in the status line come from Git. It is asked every 5 seconds while you type and less and less often while nothing changes, at most once a minute. A branch you switch elsewhere can therefore show up late, the next key brings it up within 5 seconds. With `"hide": ["git"]` in the preferences Git is not asked at all.

A closed window, SIGTERM and SIGHUP end the running turn like Esc and then the client. After SIGTERM it prints the entries that were not started. The session can be continued without `/restore`. An extension call that was cut off and a hard kill during a check or tool still leave an unresolved effect.

## Local extensions

User skills live under `~/.amd-engine/skills/NAME/SKILL.md`. Project directories `.amd-engine/skills`, `.agents/skills` and `.claude/skills` require `--trust-project`. Give the file a front matter block with a name and a one-line description. `manual-only: true` or `disable-model-invocation: true` blocks automatic activation. Use `/skills SOURCE/NAME` to disambiguate, `/skills auto` to enable explicit `$name` references and `/skills off` to clear. Reselect changed files. Links must resolve inside your home directory for user skills or the trusted workspace for project skills. `/skills` lists skipped links and files above 64 KiB. Registration never launches scripts.

The user file is `~/.amd-engine/mcp.json`. `/mcp` lists configuration errors alongside valid servers. A project `.mcp.json` is read only with `--trust-project`. The following example assumes a compatible local test service.

```json
{"mcpServers":{"demo":{"url":"http://127.0.0.1:8809/mcp","timeout_ms":5000}}}
```

For stdio use `command` with an absolute executable under `/usr/bin` and an `args` array instead of `url`. The Bubblewrap child has a private network namespace, a read-only system tree, temporary storage and a cleared environment with PATH. No inherited home or project. The HTTP client accepts numeric loopback only. A loopback service can itself have network access. Use only a service you trust. Never put credentials into config, arguments or output. The filter can catch only known patterns.

1. Inspect `/mcp`, then `/mcp inspect demo`. Review the target and use the exact start command it returns. Use `/mcp restart demo` to preview a reconnect. Stop with `/mcp stop demo`.
2. Run `/mcp list demo [FILTER]` to refresh discovery, then `/mcp load demo TOOL`. At most eight schemas enter a request. `/context` shows the last measured prompt delta. Refresh after catalog changes.
3. `/mcp call demo TOOL {}` calls once as the user. For the model, `/mcp allow demo TOOL {}` authorizes one exact argument object. Object key order is immaterial. Array order and values must match. Replace `allow` with `session` for the connected session or `project` for a persistent rule on trusted isolated stdio. Project rules store argument hashes outside the checkout. Use `/mcp deny demo TOOL` on a loaded tool to revoke. `/mcp unload demo TOOL` removes its schema.
4. Results larger than 4096 bytes return an excerpt and object ID. Page with `/mcp read ID BYTE_OFFSET`. Inspect unknown outcomes before retrying. Reconnection is explicit and never replays a call.

See the [test report and release decision](cli-tui-report.md) before relying on untested features.
