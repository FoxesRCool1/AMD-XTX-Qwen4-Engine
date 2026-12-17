# Test environment

Step 04 of the [work list](../../../todo/2026-12-16-h00.md), built 2026-12-16. Tests T01 to T24 and M01 to M50
run in it. It takes the binaries of any build state as arguments, so A, B and C get the same fixtures.

```sh
cd ~/AMD-Engine-h00
A=~/AMD-Engine-h00-a/target/release
tools/harness/h00_control.py $A/crimson                                # 30 checks, 30 s, no GPU, no model
tools/harness/h00_control.py $A/crimson --card $A/crimson-server    # one more with the real model
```

Run the control first on every new machine, kernel and build state. `h00_suite.py` includes it as `lab-control`.
Exit code 1 means a failed check, 3 a check that could not run here.

## Parts

| File in `tools/harness` | What it gives |
|---|---|
| `h00_lab.py` | Empty HOME, own XDG, temporary and session directories, a fixed set of variables. Project as a clone of a local bare remote with staged, unstaged, new, deleted and stashed work. PTY through the existing `tools/cli/terminal.py`. File manifest, Git state, process search |
| `h00_watch.py`, `h00_calls.py` | Observer. Follows all children and threads, writes one JSON line per file change, open, program start, exit, signal and connection. Refuses connections that would leave the machine and name lookups, and still counts them |
| The same, with `rules` | Barriers and faults at an exact system call: hold a thread until the test lets it go, kill the process, or return an error such as ENOSPC. Before or after the call, at the nth match |
| `h00_server.py` | Scripted server, moved out of `h00_golden.py`. New: refuse as the real server does (queue full, asleep, stopped, not loaded), cut or reset a stream, hang, start late |
| `h00_checks.py` | Results as JSON lines. An incomplete observation is OPEN, never PASS |
| `h00_control*.py`, `h00_actor.py` | The control run |

`strace` is not installed here and cannot hold a process at a call. The observer uses ptrace with a seccomp
filter instead, needs no root and stops only the calls it reports.

A test looks like this:

```python
with check("T10: another editor saves before apply") as row, Lab() as lab:
    rule = {"name": "gate", "calls": ["rename"], "path": "*/app.py", "do": "hold"}
    proc = lab.start([CLI, "agent", ...], [rule])
    lab.wait(proc, "gate")                 # the product is about to replace the file
    (lab.project / "app.py").write_text("other editor\n")
    lab.release(proc, "gate")
    events = read(lab.log(proc))
    assert not lab.outside(events) and not net(events, "external", "name")
```

## What the control run shows

[Record for state A](../../../bench/results/H00-20261216/control-a.jsonl), 31 of 31 checks pass.

| Question | Result |
|---|---|
| Does the observer see known events? | 43 of 43: 24 file changes, 1 by a daemon after its parent ended, 3 starts, 3 exits, 2 signals, 10 socket calls. Names with Unicode and raw bytes, relative paths, linked directories, threads and grandchildren included |
| Does it invent any? | No. The manifest and the observer name the same files |
| Would a gap be noticed? | Yes. With one of seven calls left out of the report, exactly its events are missing. A killed observer ends the program and leaves the test OPEN |
| Do barriers hold? | Yes. Old file before a rename, new file after it, a second editor in between, crash on both sides, ENOSPC, EIO and EACCES |
| Does the manifest see quiet changes? | Yes, also the same size with the old time stamp. Git state separates seven changing commands from `status` and `diff` |
| Does it work with the real client? | Edit with sandboxed check, terminal in a Git project, crash at the first `fdatasync` of the session database |
| Does watching change the client? | No. 15 frozen sessions are equal with and without it, 7.7 s against 8.5 s |
| Does it work with the model on the card? | Yes. Loaded, answered and ended with 0. Weights opened for reading only, no connection attempt, only driver caches written |

**Stability.** 48 of 48 runs passed, 16 at a time, 12 of them four to a core. Earlier rounds found two
errors in the tools, both fixed: a process killed while the observer read its arguments was reported as not
observable, and `h00_golden.py` compared the hash of a check log that contains the run time. The recorded
`golden-a.json` is unchanged.

**One slip.** The first version of the control left two calls unobserved for its gap test and therefore did not
refuse them. A few connection attempts went to addresses reserved for documentation (192.0.2.0/24,
2001:db8::/32) and lookups for `h00-control.invalid` to the configured resolver. Since then the observer
refuses these calls in every mode.

## Limits

- Linux on x86_64 only. io_uring and 32-bit calls are reported as `blind` and make a test OPEN. Neither occurred.
- Content is not recorded. Where data went (T08) has to come from the requests the server saw and from a
  search through the files.
- Writes to files that are already open appear only if a rule names the call. The manifest shows their effect.
- Paths inside a sandbox belong to its own root and carry `sandbox`. What reaches the disk shows in the manifest.
- A lookup through D-Bus would show up as a Unix socket with its path, not as `name`.
- Observed programs gain no rights through setuid files.
- An injected ENOSPC is one failing call, not a full disk. Step 07 needs a small file system as well.
- There is no virtual clock. Races use barriers. Tests of waiting times need real time or a Rust test.
- Run times under observation are no measurements.
