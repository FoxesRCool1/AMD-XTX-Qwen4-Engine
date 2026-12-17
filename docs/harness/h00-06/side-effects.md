# Unrequested side effects · T01 to T08

Step 05 of the [work list](../../../todo/2026-12-16-h00.md), 2026-12-16. Question: does a program read,
write, send, start or fetch anything that nobody asked for?

```sh
T=target/release; N=target/native-blink/release     # N is built with cli/native,cli/blink,server/blink
tools/harness/h00_effects.py $T/crimson $T/crimson-server --blink $N/crimson $N/crimson-server
tools/harness/h00_effects.py $T/crimson $T/crimson-server --blink … --card --only card   # real model
tools/harness/h00_effects.py $T/crimson $T/crimson-server --checkout DIR --only T05      # observed build
```

Everything runs in the [test environment](test-environment.md) under its observer. What a command may do was
written down in [h00_contract.py](../../../tools/harness/h00_contract.py) before the first run and amended
once: SQLite opens an existing database writable even to read it. The manifest shows that the content stays.

## Result

| State | Host, 84 checks | Build, 5 checks | Card, 10 checks |
|---|---|---|---|
| A `e57b2b8` | 79 PASS, **5 FAIL** | 5 PASS | 8 PASS, **1 FAIL**, 1 not possible |
| `5add479`, with the fixes of this step | 84 PASS | 5 PASS | 10 PASS |

| Failed in A | Cause | Now |
|---|---|---|
| **A new, untrusted project starts a program** | F24. The agent lists files with Git. Git fetches missing objects of a partial clone by itself, and the remote in `.git/config` can be a command (`ext::`) | No transport and no fetch for any Git call of the agent |
| A trusted partial clone connects to its remote, again every 5 s while the terminal is open | F24, through the count of changed lines | The same |
| `status` creates an empty `history.sqlite` | F04, first part | The database is opened without creating it. Message "cannot open the session database" |
| `agent --offline` does not say what it refuses. Neither help names the other contract | F06 | The message names the reason. [Both contracts](../../setup.md#offline-operation-and-storage) are in the help and in the setup guide |
| An inherited variable makes the server write token IDs that can be turned back into text, mode 0644 | F10 | Only with `--test-token-log`, mode 0600, shown by `--print-config` and at the start |

F24 needs a prepared `.git/config`. `git clone` does not copy one, an unpacked archive with a `.git` directory does.

## What was shown

| Test | Shown |
|---|---|
| T01 | 15 wrong model selections (missing, cut off, no GGUF, other architecture, directory, `models/`), each with `info`, `--print-config` and a server start. All stop, name the file or the architecture, and never open the working pair that lies in the search path. Two matching pairs: the program asks. Missing Blink bundle or encoder: the ordinary path runs and reports the fallback, `enforce` refuses |
| T02 | 12 server settings (context, K/V format, MTP, sequences, prefill, vision) select the same two files. With the model: four starts with other settings, same answer before and after, no changed file. Both SHA-256 sums equal the documented ones afterwards. Profiles, context and `/model` in the agent open no weights, also after a restart of the session |
| T03 | 19 commands without a session, 22 on a session (with and without Git), 17 input lines in a chat, five server requests. No hidden inference, no model load, no leftover process after `/quit`, end of input, SIGTERM, SIGINT and SIGKILL |
| T04 | Server and client, and the native client with a sandboxed check, work in a network namespace with loopback only. **No connection attempt and no name lookup leaves the machine, children included.** The native client opens no socket at all |
| T05 | Build from an empty target directory without network: 46,000 observed events, nothing outside the target directory and the private `CARGO_HOME`. A missing crate and a missing `glslangValidator` are named. Neither program links a download, TLS, resolver or update library |
| T06 | There is no installer, service, timer or updater. Build, client and terminal leave shell profiles, autostart and timers of the test HOME untouched |
| T07 | A new project with hooks, monitor, filters, pager, `.mcp.json` and skills starts only Git. A trusted one is listed, not started. An extension needs start, load and allow, loses the permission after one call, and loses everything at the end of the process. Without bubblewrap nothing runs outside the sandbox and no check passes |
| T08 | Table below |

## Where content goes

| Content | Session store | Request to the server | Shown by | Anywhere else |
|---|---|---|---|---|
| Your text, tool results | yes | yes | `agent recall` | no |
| Attachment | yes | yes | – | no |
| **Project files the model never read** | **yes**, the snapshot holds every accepted source file | no | – | no |
| Arguments of a registered extension | no | no | `/mcp` | command line of its process |
| Key variables (`OPENAI_API_KEY`, `HF_TOKEN` …), `tui.json`, `.gitconfig`, `.env`, `credentials.json`, `.mcp.json` of an untrusted project | no | no | – | no |

Server log, `--diagnostics` and `--round-log` hold no content. The sandbox and extensions see
`PATH`, `PWD` and `LANG` or `LC_CTYPE` only.

## Limits

- With `--trust-project` the terminal counts changed lines, and Git runs the clean filters of the project for
  that. This is [documented](../../cli-tui.md#find-an-action) and unchanged.
- The card runs used contexts of 32,768 and 65,536 on one machine. Long operation follows in step 08.
- Mesa writes its shader cache below `~/.cache`. [Setup](../../setup.md#offline-operation-and-storage) says how to switch it off.
- Both original bundles contained the builder’s home path. [Step 30](../h00-5/step30.md#new-local-evidence) fixed F25 for newly packed XTX bundles.
- The observer sees calls, not content. T08 searches the files, the requests and the output for markers.
