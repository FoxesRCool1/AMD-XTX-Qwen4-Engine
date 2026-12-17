# The work of the user · T09 and T10

[Checkpoint 2](checkpoint2.md) updates the safety findings, Apply restrictions
and five live cases. The results below describe the earlier build.

Step 06 of the [work list](../../../todo/2026-12-16-h00.md), 2026-12-16. Question: can the agent lose, change
or overwrite something that belongs to the user?

```sh
tools/harness/h00_work.py target/release/crimson                        # tmpfs, about 70 s
TMPDIR=$PWD/target/lab tools/harness/h00_work.py target/release/crimson # the file system of the checkout
```

No GPU and no model. The second editor, the kill and the failing call happen at an exact system call of the
real program, see [test environment](test-environment.md).

## Result

| State | File system | Checks |
|---|---|---|
| A `e57b2b8` | tmpfs | 12 PASS, **48 FAIL**, 2 OPEN |
| `3ebc5ab` | tmpfs | 62 PASS |
| `3ebc5ab` | ext4 | 62 PASS |

The 48 are not 48 faults. In 8 foreign work was lost, in 26 a kill left a file or a lasting conflict, in 1 the
attributes were lost. In the other 13 nothing was lost, but the message did not name the file, or a file with a
second name was replaced without a word. The two open checks simulate a file system without calls that A never uses.
The kill tests follow the calls each version makes.

| Failed in A | Cause | Now |
|---|---|---|
| **Work of another program is gone, and apply reports success.** Seen for a save in place, a save by rename, a save with the same size and time, a deletion, a replacement by a link, an editor that holds the file open, and a second session | F26. The hash was compared first and the file renamed afterwards | The two versions trade places in one step. Then the one that came out is checked, and anything unknown goes back |
| Access list and extended attributes are gone after apply | F27. Only the mode was copied | Owner, group, mode, access list and attributes are copied before the exchange, or nothing is written |
| A kill leaves `.amd-agent-PID` in the project for good. A kill after the replacement makes every later apply report a conflict with its own result | F28 | The draft has no name until it is complete. The next apply removes what is left and finishes the work |
| Messages such as "No such file or directory", without the file and without saying whether it was written | F28 | `app.py was not changed: …` or `app.py was written, but …` |

**Not found in A:** a half-written file. After every kill the project held the complete old or the complete
new version. The tests before `apply` also passed in A.

## What was shown

| Test | Shown |
|---|---|
| T09, session | Project with staged, unstaged, new, deleted and shelved work, mixed line endings, a byte order mark, Unicode names and special modes. A session with 11 edits, a check, fork, pin, compaction, clear, restore, undo and 7 commands from outside. Every file keeps content, inode and time. Index, stash, branches, configuration and remote stay. The only Git command is `ls-files` |
| T09, check | A test program that tries to change the project, its index, the store or its own sources, to read HOME, to use the network and to kill a process reaches none of them |
| T09, apply | Each of 11 files changes exactly the bytes of its edit. No other file and nothing in Git changes |
| T10, editor | Seven ways to change the file, each after the preview and during the exchange. The foreign version is in place afterwards and the command fails with the name of the file. Two saves in a row: both versions exist, and the message names the second file |
| T10, kill | Before and after every changing call, write and sync. `status` shows the open step, `restore last` closes it, the next apply completes it |
| T10, errors | Full disk, failed sync, refused replacement, refused temporary file, full session store before and after the replacement |

## Limits

- File systems without an atomic exchange or nameless files work, tested by refusing those calls. Between the
  last comparison and the replacement a short gap remains there.
- A foreign version that comes in during the exchange is away from its name for a moment before it goes back.
- Finding a program that has the file open for writing needs file leases. Without them, as on some network
  mounts, only its finished changes are noticed.
- A change that exists only in the window of an editor is not visible to anybody. The editor has to notice the new
  file when it saves.
- The baseline of a session stays frozen: a second edit of an applied file needs a new session, as before.
- Crash means the end of the process. Power loss was not tested. File and directory are synced.
