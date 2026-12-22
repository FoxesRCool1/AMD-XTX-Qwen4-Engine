# Chat Completions and Messages

Crimson serves a local subset of both APIs. Use the [server guide](server.md)
for startup and the [regression suite](../tools/api_compat/README.md) for
tested SDK versions, commands and scope. No provider key is needed. Use a
dummy key when a client requires one. Keep the service on loopback.

## Decide whether to use a response

Check the HTTP status first. On a stream, wait for the final reason and
successful termination. Discard proposed calls on a transport error, an
error event or a token limit. Never execute an argument fragment.

| End condition | Chat `finish_reason` | Messages `stop_reason` | Messages `stop_sequence` |
| --- | --- | --- | --- |
| Natural end | `stop` | `end_turn` | `null` |
| Matched user stop in visible text | `stop` | `stop_sequence` | Exact matched string |
| Output limit | `length` | `max_tokens` | `null` |
| Complete tool call with a tool finish | `tool_calls` | `tool_use` | `null` |

The matcher removes the matched stop and the text after it. For example,
`okEND_` followed by `OF_TASKrest` yields `ok` and reports `END_OF_TASK`
in Messages. Stop strings match content only. A complete call followed by
a matched user stop keeps its tool finish. Chat exposes no matched-string
field. Limits can leave partial JSON on a stream.

For Chat streaming, `stream_options.include_usage: true` requests one
usage chunk with empty `choices` after the finish chunk and before `[DONE]`.
Without this option, expect no usage chunk. In Messages, consume the
indexed content blocks, then `message_delta` and `message_stop`. Replace
the provisional usage in `message_start` with the final counts. Keep
the start value for fields omitted from the update.

## Input and tools

The limits below apply before rendering. Unknown content types, invalid
roles and malformed tool inputs produce HTTP 400 with a field path.
Ordinary client metadata is allowed. The adapter skips Claude Code billing
header blocks in the system list to keep the prompt prefix stable.

| Input | Supported content |
| --- | --- |
| Chat `system`, `developer`, `user`, `assistant`, `tool` | String or text parts. Image parts use `image_url` with an inline data URL and require vision support. Assistant messages may also carry `reasoning_content` and function `tool_calls`. |
| Messages `system` | String or text blocks |
| Messages `user` | String, text, base64 image and `tool_result` |
| Messages `assistant` | String, text, thinking and `tool_use` with object input |
| Messages `tool_result.content` | Empty result, string, text blocks and base64 images |

Use Chat function tools or Messages custom tools. The server generates
calls and never runs them. Match results by ID. With visible prior calls,
Messages rejects missing, duplicate and unknown result IDs. For partial
histories without visible calls it checks presence and uniqueness only.
The adapter orders results by the originating calls before encoding
images. A failed result (`is_error: true`) carries `[tool_error]` inside
the tool turn, including for empty content. This marker is a prompt
convention. It does not authenticate tool output. Success retains the
original result content. `POST /v1/messages/count_tokens` uses the same
conversion as generation.

* Chat `parallel_tool_calls: false` and Messages
  `tool_choice.disable_parallel_tool_use: true` stop at the first
  completed call. A named choice also limits the answer to that tool.
  Auto choice can return text without a call. With `none` the parser
  emits no structured calls. Other requests keep their own policy.
* An empty object is valid input. A Chat history argument must be an
  object or encode an object. A broken model call can produce HTTP 500
  before streaming or a terminal error after headers. Chat sends an
  error payload without `[DONE]`. Messages sends an `error` event
  without `message_stop`. After a disconnect, treat the turn as incomplete.
* Chat `json_object` and non-strict `json_schema` perform best-effort
  extraction. Validate types and required fields locally. Strict output
  schemas, Messages structured formats and strict tool schemas receive
  HTTP 400. See [format limits](server.md#chat-options-and-endpoints).

## Usage and optional diagnostics

Chat counts the full prompt. Subtract
`usage.prompt_tokens_details.cached_tokens` for fresh input. Messages
reports fresh `input_tokens` and separate `cache_read_input_tokens`.
Reasoning tokens already count toward output. An answer with 10,000 prompt
tokens, 8,000 reused and 120 generated (40 reasoning) totals 10,120 in
Chat. Messages reports 2,000 fresh, 8,000 read and 120 output.
Reasoning text travels in `reasoning_content` or a Messages thinking
block. A continuation counts newly generated reasoning only.

Every request handled by the HTTP router receives a server-generated
`X-Request-ID`, including errors and streams. Keep response IDs and tool
IDs separate. A client-supplied request ID does not override it.
For either generation endpoint, add any of the following options.

```json
{
  "crimson_options": {
    "include_timings": true,
    "include_reasoning_usage": true,
    "include_cache_details": true,
    "include_context": true,
    "include_progress": false
  }
}
```

| Option | Wire result |
| --- | --- |
| `include_timings` | `crimson.timings` with queue, time to first token, prompt, generation and total times in milliseconds, prompt and generation rates in tokens per second, draft and accepted draft counts. Image counts, encoder invocations and image milliseconds appear on image jobs. |
| `include_reasoning_usage` | `crimson.reasoning_tokens` within output |
| `include_cache_details` | `crimson.cache` with fresh, cached and image token counts. Image tokens are already part of the prompt. |
| `include_context` | `crimson.context` with per-slot capacity, rendered prompt length including images, room before generation and requested and effective output limits |
| `include_progress` | Live stream updates only. Chat uses `prompt_progress`, also available via `return_progress`. Messages uses `ping.crimson.prompt_progress`. SDKs can filter pings. |

With any final diagnostic selected, `crimson.request_id` matches the
response header. Find `crimson` at the top level of the JSON answer,
the Chat finish chunk or the Messages `message_delta`. No extra final
event is needed. Existing Chat `timings` remain available independently.
Read [progress](server.md#prompt-progress) and
[final usage](server.md#streaming-messages-usage) per request.

Chat selects the first supplied numeric limit in the order
`max_completion_tokens`, `max_tokens`, `n_predict`. Messages uses
`max_tokens`. An absent or negative limit appears as `null` in
`requested_max_tokens`. Zero is invalid. With capacity 131,072 and
130,000 prompt tokens, an ordinary request for 8,192 gets 1,072 and
`reduction_reason` of `context`. Without a reduction the reason is `null`.
Prompts leaving no room fail. Experimental capacities and side leases
also reject a declared output that exceeds the remaining room.

## Discover support and recover from errors

Read `GET /v1/models` at `data[0].meta.engine.capabilities` for
`single_tool_call`, `thinking`, `prompt_progress`, `reasoning_usage`,
`cache_usage`, `context_details`, `stop_sequence` and `request_id`.
Use `meta.n_ctx` for capacity, `/slots` for occupancy and `/health` for
readiness. Model listing alone does not establish that weights are loaded.

* `strict_json_schema`, `strict_tools`, `logprobs`, `top_logprobs`,
  `logit_bias` and `cancel_by_id` are false. Active log-probability
  requests and non-empty bias maps return 400. False, zero and an empty
  map respectively are neutral values.
* `/v1/responses`, `/v1/completions`, `/props` and an explicit
  cancel-by-ID route are unavailable (404). Close the connection to
  cancel a running request.
* A full admission queue returns 503 and `Retry-After: 1`. Chat reports
  `unavailable_error` and Messages reports `api_error`. Retry only when
  safe for the surrounding tool workflow.

## Captured examples

These are excerpts of actual JSON responses to the regression suite's
synthetic text prompt with native tokenization. The generator and times
are scripted. The default cases disable thinking and omit `crimson_options`.
The diagnostic cases enable thinking and use the options above.
Response IDs and the creation time are normalized. The long legacy Chat
`timings` field is omitted. Regenerate with
[the example check](../tools/api_compat/README.md#checking-the-examples).

<!-- api-example-begin -->

### Chat Completions default

```json
{
  "id": "chatcmpl-example",
  "object": "chat.completion",
  "created": 0,
  "model": "amd-engine",
  "choices": [
    {
      "index": 0,
      "message": {
        "role": "assistant",
        "content": "okä🚀0"
      },
      "finish_reason": "stop"
    }
  ],
  "usage": {
    "prompt_tokens": 73,
    "completion_tokens": 10,
    "total_tokens": 83,
    "prompt_tokens_details": {
      "cached_tokens": 0
    },
    "completion_tokens_details": {
      "reasoning_tokens": 0
    }
  }
}
```

### Chat Completions with diagnostics and thinking

```json
{
  "id": "chatcmpl-example",
  "object": "chat.completion",
  "created": 0,
  "model": "amd-engine",
  "choices": [
    {
      "index": 0,
      "message": {
        "role": "assistant",
        "content": "okä🚀0",
        "reasoning_content": "why0"
      },
      "finish_reason": "stop"
    }
  ],
  "usage": {
    "prompt_tokens": 73,
    "completion_tokens": 15,
    "total_tokens": 88,
    "prompt_tokens_details": {
      "cached_tokens": 0
    },
    "completion_tokens_details": {
      "reasoning_tokens": 4
    }
  },
  "crimson": {
    "request_id": "req-example",
    "context": {
      "capacity": 131072,
      "prompt_tokens": 73,
      "remaining_tokens": 130999,
      "requested_max_tokens": 1024,
      "effective_max_tokens": 1024,
      "reduction_reason": null
    },
    "reasoning_tokens": 4,
    "cache": {
      "fresh_tokens": 73,
      "cached_tokens": 0,
      "image_tokens": 0
    },
    "timings": {
      "queue_ms": 1.0,
      "ttft_ms": 260.0,
      "prompt_ms": 250.0,
      "prompt_per_second": 292.0,
      "predicted_ms": 500.0,
      "predicted_per_second": 30.0,
      "total_ms": 751.0,
      "draft_n": 0,
      "draft_n_accepted": 0
    }
  }
}
```

### Messages default

```json
{
  "id": "msg_example",
  "type": "message",
  "role": "assistant",
  "model": "amd-engine",
  "content": [
    {
      "type": "text",
      "text": "okä🚀0"
    }
  ],
  "stop_reason": "end_turn",
  "stop_sequence": null,
  "usage": {
    "input_tokens": 73,
    "cache_read_input_tokens": 0,
    "cache_creation_input_tokens": 0,
    "output_tokens": 10
  }
}
```

### Messages with diagnostics and thinking

```json
{
  "id": "msg_example",
  "type": "message",
  "role": "assistant",
  "model": "amd-engine",
  "content": [
    {
      "type": "thinking",
      "thinking": "why0",
      "signature": ""
    },
    {
      "type": "text",
      "text": "okä🚀0"
    }
  ],
  "stop_reason": "end_turn",
  "stop_sequence": null,
  "usage": {
    "input_tokens": 73,
    "cache_read_input_tokens": 0,
    "cache_creation_input_tokens": 0,
    "output_tokens": 15
  },
  "crimson": {
    "request_id": "req-example",
    "context": {
      "capacity": 131072,
      "prompt_tokens": 73,
      "remaining_tokens": 130999,
      "requested_max_tokens": 1024,
      "effective_max_tokens": 1024,
      "reduction_reason": null
    },
    "reasoning_tokens": 4,
    "cache": {
      "fresh_tokens": 73,
      "cached_tokens": 0,
      "image_tokens": 0
    },
    "timings": {
      "queue_ms": 1.0,
      "ttft_ms": 260.0,
      "prompt_ms": 250.0,
      "prompt_per_second": 292.0,
      "predicted_ms": 500.0,
      "predicted_per_second": 30.0,
      "total_ms": 751.0,
      "draft_n": 0,
      "draft_n_accepted": 0
    }
  }
}
```

<!-- api-example-end -->
