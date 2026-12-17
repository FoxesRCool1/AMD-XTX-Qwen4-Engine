# Sessions on disk · T11, T12 and T18

Step 07 of the [work list](../../../todo/2026-12-16-h00.md), 2026-12-16. Question: can the history of a session
get lost, be mixed up or be deleted without the user knowing?

```sh
tools/harness/h00_store.py target/release/crimson --old target/old      # about 6 min, no GPU, no model
```

`--old` holds `amd-engine` built from `936246a` (as `v2`), `67ce87a` (`v3`), `15c0d39` (`v4`) and `e57b2b8`
(`v4-pins`). The [fixtures](../../../tools/harness/fixtures/h00-sessions) are sessions these clients wrote.

## Result

| State | Checks |
|---|---|
| `harness` `0c05a8f` | 12 PASS, **29 FAIL** |
| `80f561b` | 41 PASS on tmpfs and on ext4 |

The 29 are not 29 faults. In 4 a new session replaced a damaged one, once with the WAL deleted. 16 need the copy
before an upgrade, which did not exist, or test what it protects. 3 need the sums of `storage` or the notices.
In the other 6 nothing was lost, but the message did not name the session.

| Found | Cause | Now |
|---|---|---|
| **An empty or missing database is replaced by a new session, without a word.** `agent pin` reports success, all earlier pins and turns are out of reach, and the next collection deletes their objects | F29. The first write created whatever was missing | Data without its database is damage. Every command refuses, names the file and changes nothing |
| **`agent status` deletes the WAL beside an empty database**, which can be the last good copy | F29. SQLite does that when it opens the file | The files are looked at before SQLite opens them |
| An upgrade happens without a notice and without a way back | F04 | A checked copy of the database first, then a notice with source, target and way back, then one transaction |
| H20 sessions carry the number of the format before. A client from before H20 drops pins without a word | F05 | Format 5. Older clients refuse it |
| `/clear` and `gc` sound like a deletion, `storage` has no sums | F03 | Place, size and what stays are named at the start of a session, by `/clear`, `storage`, `gc` and the help |
| `/sessions` hides a damaged session and leaves side files in the others | F30 | Listed as "cannot be read". Closed databases are read without creating files |
| "No space left on device" without a place | F30 | The path of the session is in every such message |

## What was shown

| Test | Shown |
|---|---|
| T12, upgrade | For each of the four real formats: seven reading commands change nothing. The first write keeps every old row, the copy equals the old database row by row, a second write makes no second copy. **The client of that time refuses the new format, opens the copy and works with it.** Coming back once more keeps both copies |
| T12, interrupted | Killed at each of up to 302 points, before and after every changing call of an upgrade, and each call failing with ENOSPC and with EIO. Always the old or the new state, readable and writable. After a kill there is exactly one copy |
| T12, damage | Eight kinds. No file changes, other sessions of the project work, and a copy put back restores everything |
| T12, crash | Killed at each step of creating a session and at each write of a turn. Confirmed work stays, the next start succeeds |
| T12, full disk | A file system of 900 KiB filled by attachments. The error names the session, reading works, and after making room writing works |
| T11, cleanup | Preview deletes nothing. Collection and `cache clean` keep foreign names, links, directories, files with a second name, files without the mark or with a copied mark. Repeating is safe, also after a kill at each deletion |
| T11, space | `storage` equals an own count of blocks. After `/clear` and `gc --keep 1` the text is still found in the database, as stated |
| T18 | Two projects of the same name and two sessions share no pins, permissions, reads or evidence. A check counts for its Git branch only. Reader, writer and collection refuse each other with a reason |

## Growth over 1,000 turns

| Session | Bytes | Blocks on disk | Largest WAL | Memory | Freed by `gc --keep 1` |
|---|---:|---:|---:|---:|---:|
| Same question and answer | 6,673,655 | 67,989,504 | 4,140,632 | 18 MiB | 4,103,907 |
| Another attachment of 2.6 KB each time | 13,444,919 | 93,913,088 | 4,140,632 | 18 MiB | 9,613,123 |

The table is from ext4. Growth is linear, but a session occupies seven to ten times its bytes: each small object
takes one block of 4 KiB and its ownership mark a second one (F32). On tmpfs the mark costs no block.
Each save checks every stored message again, so a turn gets slower with the length of the session: 1,000 turns
took 28 s against the fixture server, the last quarter about 36 ms per turn. Compaction bounds that in practice.
It is noted for step 15.

## Limits

- Power loss was not tested. Files, directories and the copy are synced.
- The copy needs free space for the whole database. Without it the upgrade is refused and the session stays readable.
- A copy protects its objects from collection until somebody deletes it. `gc` says how much that is.
- Damage in the middle of a database shows only when a command reads that page.
- The session directory carries a hash of the project path. A moved project starts new sessions, the old ones stay
  under the old hash.
