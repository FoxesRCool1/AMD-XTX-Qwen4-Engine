# Processes and resources · T13 to T17 and T22

Step 08 of the [work list](../../../todo/2026-12-16-h00.md), 2026-12-16. Question: does anything stay behind,
grow without end, retry without pause or stop working because of output, a signal, an outage or a full card?

```sh
T=target/release; N=target/native-blink/release     # N is built with cli/native
tools/harness/h00_run.py $T/crimson                                       # 14 min, ten of them idle
tools/harness/h00_run.py $T/crimson --card $T/crimson-server --native $N/crimson        # 5 min
tools/harness/h00_run.py $T/crimson --card $T/crimson-server --only soak --minutes 30
```

## Result

| State | Host, 68 checks | Idle, 10 terminals for 10 min | Card, 13 checks | Soak |
|---|---|---|---|---|
| A `e57b2b8` | 46 PASS, **22 FAIL** | measured | the two with an unwritable log: **2 FAIL** | – |
| `d5a86aa` | 68 PASS | measured | 13 PASS | PASS, 30 min |

Ten of the 22 are one fault, seen with different output.

| Found | Cause | Now |
|---|---|---|
| **A passing test run is reported as not passed** if it writes more than 512 KiB to one stream. Nothing says that output is missing, the model sees the middle of the log as its end | F33. Only the first 512 KiB were kept, the verdict of a test runner comes last | First and last 256 KiB, a line in between and `left_out` with the number of bytes |
| **After SIGTERM, SIGHUP or a closed window during a check every further command refuses** with "unresolved effect" | F34. Only Ctrl+C and `cancel` settled the check | All of them end the turn in the same way. The process then ends with the signal it got, under `nohup` SIGHUP stays ignored |
| Entries waiting in the terminal disappear at SIGTERM | F34 | Printed after the terminal is restored, arguments of private commands hidden |
| Ctrl+C has no effect at the prompt of `agent chat` after the first turn | F34. The signal handler stays installed and nobody listens | The prompt gives the signal back |
| **A Git filter that hangs leaves two processes behind every 7 s**, and the branch disappears | F35. Git was killed, its child was not | The whole group ends after 2 s, the branch stays |
| **The server ends with 101 when its log cannot be written**: full disk, or the program behind `2>&1 \|` has gone. The client does the same with its output | F36. `eprintln!` and `println!` panic | Lost lines do not stop the server. The client ends with 2 and says why |
| The terminal does not react while a PDF is read, up to 15 s. Its text is limited only after reading, 61 MiB at most | F20 | Read beside the terminal, Esc stops it, reading ends at 8 MiB |

The first version of the fix for F34 had a fault of its own: the turn could end before the terminal saw the
signal, and the next entry was started. It failed in 72 of 144 runs. After the correction 432 of 432 passed.

## Idle terminals, ten minutes

CPU includes the Git calls. Memory, open files and threads did not change in any cell, before or after.

| Terminal | CPU s | Wakeups | Git starts | Connections |
|---|---:|---:|---:|---:|
| 100 files | 0.10 → 0.00 | 773 → 76 | 125 → 16 | 1 → 1 |
| 5,000 files | 0.13 → 0.01 | 784 → 74 | 125 → 16 | 1 → 1 |
| 20,000 files | 0.12 → 0.01 | 788 → 73 | 124 → 16 | 1 → 1 |
| 100 files, trusted | 0.30 → 0.02 | 1,120 → 103 | 249 → 31 | 1 → 1 |
| 5,000 files, trusted | 0.99 → 0.21 | 1,037 → 98 | 249 → 31 | 1 → 1 |
| 20,000 files, trusted | 3.24 → 0.31 | 1,026 → 97 | 247 → 31 | 1 → 1 |
| 5,000 files, trusted, Git hidden | 0.99 → 0.00 | 1,025 → 0 | 247 → 1 | 1 → 1 |
| No server | 0.14 → 0.00 | 1,410 → 185 | 125 → 16 | 309 → 46 |
| Server accepts and never answers | 0.13 → 0.01 | 1,147 → 253 | 125 → 16 | 206 → 38 |
| Server starts after 5 min | 0.12 → 0.00 | 1,096 → 132 | 125 → 16 | 160 → 25 |

**The load was small before as well**, half a percent of one core in the worst cell. What was missing was an end
to it (F02). The price of the longer pauses: without a key a late server shows up after 14 s instead of 1 s, and
a branch switched elsewhere after up to a minute instead of 5 s. A key brings both back within 5 s. Typed text
was on the screen after 18 ms in both states.

The client was measured before two later changes to how it ends. Nothing about polling changed after that.

## What was shown

| Test | Shown |
|---|---|
| T13 | Tests with 2 MB on either stream or both, 200 MB without a line end and all byte values, passing and failing: verdict right, 1 MiB kept, 13 MiB client memory. An extension that answers with 3 MB or never stops is refused and ended. 20 MB from the model are refused. 133,000 pieces of text leave the keys usable. Round log: 243 bytes per round, numbers only, it grows until somebody deletes it |
| T14 | 33 combinations: Esc, Ctrl+C, `cancel`, SIGINT, SIGTERM, SIGHUP, closed window, end of input and SIGKILL, during a check whose children ignore signals, during an answer, with waiting entries and at the prompt. No process is left, the server sees the connection close, the session goes on. Only after SIGKILL during a check `/restore last` is needed, as documented, and nothing is repeated |
| T15 | Esc ends one turn, waiting entries follow in order and the draft stays. `/stop` locks the plan of a live job with two waiting changes: a restart starts nothing, and `/live-resume` runs exactly the chosen step. After a crash the plan can be read, resuming is refused |
| T16 | Missing, late and hanging server: one message, keys stay usable, `--seconds` holds. A stream cut at six places, closed or reset: the call never runs, the request is sent once. Cut after a tool has run: it ran once, and the next request tells the model |
| T17 | Full queue, sleeping, stopped or full card: told once with the reason, one request, and no call of unload, sleep or resume. With the model: the ninth request gets 503 and `Retry-After`. A release whose client has gone is skipped. A second server is refused in 10 ms, the first stays loaded and answers the same, and after its release the second one loads |
| T14, card | SIGTERM, SIGINT, SIGHUP and SIGKILL of the server, SIGTERM and Ctrl+C of the native client, each during an answer: the 20.5 GiB are free within 0.5 s, no kernel message |
| T22 | 100 stopped checks in one terminal, 100 answers cut off, 100 times load, answer and release: below |

## 100 times load, answer and release

Context 65,536 with the Q8 cache. Every answer is the same. Every third release went through `/sleep`.

| State | Card MiB | Host memory of the card MiB | Own memory MiB | Mapped file MiB | Files | Threads |
|---|---:|---:|---:|---:|---:|---:|
| Before the first load | 2,095 | 104 | 110 | 42 | 18 | 4 |
| Loaded, 1 | 23,055 | 167 | 146 | 11,041 | 19 | 47 |
| Loaded, 100 | 23,054 | 185 | 150 | 10,778 | 20 | 42 |
| Released, 1 | 2,095 | 104 | 145 | 31 | 18 | 37 |
| Released, 10 | 2,095 | 104 | 150 | 31 | 18 | 37 |
| Released, 100 | 2,102 | 110 | 150 | 31 | 18 | 37 |

The card includes the desktop. Load with the first answer takes 1.6 s in the median and 2.7 s at most, a confirmed release
0.24 and 0.37 s. 100 answers cut off by the client change none of the numbers, and the queue is empty 11 ms later.
100 checks stopped in one terminal leave 17 files, 2 threads and 0.8 MiB more memory.

## Thirty minutes of idling and work

Eight rounds: four minutes idle, five answers cut off, one complete answer, and a release after every third round.
The answer is the same each time. Own memory goes from 146 to 150 MiB at the first reload and stays there, with 19
files in every round and 47, later 41 threads. The card holds between 23,008 and 23,263 MiB, the desktop included.
A loaded idle server used at most 0.04 s of CPU in four minutes. No kernel message.

## Limits

- **The soak ran for 30 minutes, not for several hours** as T22 asks. Shortened on request.
- The answers on the card were short. Parked sequences and checkpoints of long contexts were not filled, and
  their limits were not measured. 4K, 32K and 128K follow in step 29.
- A refused load names the missing memory, not the program that holds it (F09). Open for step 10.
- A check that runs into its limit of 60 s reports the timeout without its output so far.
- `git ls-files` and the diff of a file are still read whole. Their size is that of the file list and of one
  accepted project file.
- Between two turns of `agent chat`, while a result is being saved, a SIGTERM can be swallowed. A second one works.
- Tested on one machine, in a pseudo terminal and not in real terminal programs.
