# Solo decoding and guarded file edits

## Automatic selection

On an RX 7900 XTX, start the server without speculation flags to use the new default.
The server tries the twelve-column verifier after allocating the model and prefill buffers.
It requires one text sequence, Q8 KV, a standard context through 262,144 tokens, no side worker
or host expert layers, and no fixed placement plan. The decoder checks device and BAR memory
before allocating the extra buffers. Other hardware and insufficient headroom keep the
four-column verifier and the usual two drafts with margins 0.5 and 1.

When twelve columns are available, the server uses up to three MTP drafts with margins
0.5, 1 and 2, the draft bridge, adaptive depth selection and longer source matches.
The target model still verifies the proposals. No saved configuration file is rewritten.

Before a GPU is opened, `--print-config` reports the base depth and margins. A
`solo_policy` of `auto` means the server will try the XTX profile at load time.
After load, check `meta.engine` in `GET /v1/models` for `spec_depth`, `margins`
and `resources.solo_verify_columns`. The automatic wide profile also reports
`draft_bridge`, `full_two` and `copy_policy`.

## Explicit settings

Set `--spec 2` to retain the previous server default or `--spec 0` to disable speculation.
The server keeps manual speculation profiles together. Supplying any of
`--spec`, `--margins`, `--no-margins`, `--call-margins`, `--no-call-margins`,
`--suffix`, `--no-suffix` or `--shortlist` disables automatic XTX selection.
The same applies when any of `CRIMSON_W12`, `CRIMSON_DRAFT_BRIDGE`, `CRIMSON_FULL_TWO`,
`CRIMSON_COPY_POLICY` or `CRIMSON_ADAPTIVE_MTP` is set, even to zero.
For example, `--margins 0.25,0.75` continues to use two drafts.
Changing sampling, the listening port or the alias does not pin the speculation profile.

* With `--spec 3 --margins 0.5,1,2 --suffix auto`, set `CRIMSON_FULL_TWO=balanced` for the four-column verifier. It requires the bridge to be unset.
* With the same arguments and `CRIMSON_W12=1 CRIMSON_DRAFT_BRIDGE=1`, set `CRIMSON_FULL_TWO=wide` for the twelve-column verifier. If the decoder falls back to four columns, wide depth selection stays off.
* Enable `CRIMSON_COPY_POLICY=long` separately to resolve ambiguous direct suffix hits in regular twelve-column solo answers. Remove the variable to disable it.

Depth selection starts at two. Four full two-token successes in the last six paid rounds permit three. At most three first-token successes in eight rounds allow one, followed by a probe after eight short rounds. Changes are limited to one step. The history is request-local and only ordinary MTP rounds in thinking and answer regions can update it. A margin cut still costs a paid draft. Mixed, tool and copy rounds reset the history. Do not combine with the legacy adaptive controller.

The long copy policy requires a regular eight-token hit. It compares up to 64 committed tokens on the left and only replaces a proposal with a strictly longer match containing a unique twelve-token prompt anchor. The request-local index is allocated lazily for prompts of at most 32768 tokens. It does not contain drafts. The window length and target verification remain unchanged. In a round log, a suffix match length above eight identifies the longer match.

For a nonempty explicit stop string the automatic profile uses the previous four-column, two-draft behavior. Manually configured profiles retain their selected width, depth and bridge with adaptive depth selection and longer source matches off for that request. The output sink recognizes the stop after committing a whole window. This preserves the configured profile's original accounting, which can include non-visible tokens. Different baseline profiles may count different numbers of internal tokens for the same visible output.

For parity tests, compile the reference and candidate with the same glslangValidator version and a fresh Cargo target directory when changing shader compilers. Check the version printed by the server, not just the executable on PATH. Different shader compilers can produce different tokens even with greedy decoding.

## Review a complete file

The Python client reads a small UTF-8 file with LF and a final newline, sends it and the instruction to the loopback server and prints a diff. The client defaults to port 18090. Pass `--port 8090` for the standard server port. The client never writes the source, runs generated code or calls tools. Only submit files suitable for the server. A preview is untrusted text.

```sh
python3 -B tools/test_crimson_edit.py
python3 -B tools/crimson_edit.py --port 8090 sample.py 'Set the initial value of count to 4.' --lines 2 4 --require 'count = 4'
python3 -B tools/crimson_edit.py --port 8090 sample.py 'Start count at 4.' --replace 'count = 0' 'count = 4' --retry 'Initialize count to 4 in its declaration.' --raw
```

The completion must end normally with a single reserved marker immediately after the final LF. No API stop string is used. Missing markers, trailing text, CRLF and incomplete output are rejected. The default limit is 4096 tokens. Use `--max-tokens` within the context budget. The maximum accepted file size is 1 MiB.

`--lines FIRST LAST` protects the surrounding lines. Only LF separates lines in the range check and diff. Unicode separators within a line remain part of that line. `--protect TEXT` checks occurrence counts and `--require TEXT` checks presence. These are review aids. `--raw` requires one or more exact `--replace OLD NEW` constraints. OLD spans must be unique and disjoint in the original. The validator checks the complete result against simultaneous replacements. Neither the constraints nor the expected result are included in model input. The optional `--retry TASK` sends one user-supplied alternate instruction for a complete but mismatching candidate. It never retries a transport error or missing frame. Validation failures produce no file on stdout and return status 2. Never redirect stdout to the input file.
