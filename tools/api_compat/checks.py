"""Extra cases with explicit IDs. Rust fixtures contain the inputs and assertions."""

import os
import re
import subprocess
from collections import Counter

from wire import require

ADAPTER = "api::anthropic::tests::"
HTTP = "contracts::"
DIAG = HTTP + "diagnostics::"
INVALID = "400 invalid_request_error"
CHECKS = {
    "wire/truncated-body": (
        ADAPTER + "incomplete_stream_ends_with_one_error",
        "one terminal api_error on EOF or body failure",
    ),
    "wire/split-crlf": (
        ADAPTER + "split_crlf_and_multiline_data",
        "valid multiline data with byte splits",
    ),
    "wire/tool-identity": (
        ADAPTER + "incomplete_tool_identity_is_never_an_executable_call",
        "no tool block without ID and name",
    ),
    "wire/absent-result": (
        ADAPTER + "absent_chat_result_cannot_be_a_successful_message",
        "adapter conversion error",
    ),
    "wire/corrupt-chunk": (
        ADAPTER + "corrupt_chunk_is_one_terminal_error",
        "one terminal api_error",
    ),
    **{
        "http/" + k.replace("_", "-"): (HTTP + "input::" + k, INVALID)
        for k in (
            "chat_history_requires_a_function_name",
            "non_object_template_options",
            "unknown_tool_choice",
            "unsupported_tool_types",
            "exact_named_choice",
            "tool_history_must_belong_to_assistant",
        )
    },
    "wire/split-ping": (
        ADAPTER + "arbitrary_sse_boundaries_preserve_unicode_and_partial_json",
        "ping and exact partial JSON",
    ),
    "wire/missing-timings": (
        ADAPTER
        + "missing_timings_error_and_disconnect_do_not_invent_final_input_counts",
        "no invented input usage",
    ),
    "wire/bad-json": (
        ADAPTER + "broken_arguments_do_not_become_empty_input",
        "adapter conversion error",
    ),
    "wire/partial": (
        ADAPTER + "invalid_fragment_ends_in_one_error",
        "one terminal SSE error",
    ),
    "wire/result-image": (
        ADAPTER + "image_and_text_error_preserves_result_id_and_order",
        "ID, marker and image",
    ),
    "http/utf8": (
        HTTP + "unicode_and_thinking_across_worker_groups",
        "exact reasoning and text",
    ),
    "http/stop": (
        HTTP + "matched_sequence_is_not_an_eos_or_a_limit",
        "matched stop vs EOS and limit",
    ),
    "http/tool-error": (
        HTTP + "errors_survive_rendering_and_counting",
        "rendered token count and error marker",
    ),
    "http/unknown-block": (
        HTTP + "meaningful_unknown_inputs_are_not_silently_removed",
        INVALID,
    ),
    "http/role": (HTTP + "chat_rejects_bad_roles_and_block_paths", INVALID),
    "http/parallel": (
        HTTP + "per_request_tool_limits_apply_before_the_second_id",
        "single, named, none, default",
    ),
    "http/tool-limit": (
        HTTP + "limits_inside_a_call_do_not_complete_arguments",
        "limit with no executable fragment",
    ),
    "http/tool-client": (HTTP + "bad_client_arguments_rejected_before_render", INVALID),
    "http/tool-model": (
        HTTP + "malformed_model_call_cannot_finish_successfully",
        "500 server_error/api_error or terminal SSE error",
    ),
    "http/best-effort": (
        HTTP + "non_strict_extraction_is_best_effort",
        "same extraction in JSON and SSE",
    ),
    "http/strict": (HTTP + "strict_schema_must_not_return_wrong_type", INVALID),
    "http/messages-format": (HTTP + "strict_messages_output_format_rejected", INVALID),
    "http/strict-chat-tool": (HTTP + "strict_chat_tool_rejected", INVALID),
    "http/strict-messages-tool": (HTTP + "strict_messages_tool_rejected", INVALID),
    "http/usage": (
        HTTP + "usage::prompt_cache_and_thinking_are_counted_once",
        "10000 + 120 with 40 reasoning",
    ),
    "http/header": (
        DIAG + "request_ids_cover_concurrent_errors_and_successes",
        "unique IDs for 400, JSON, SSE",
    ),
    "http/context": (
        DIAG + "all_extensions_are_opt_in_and_use_the_accepted_plan",
        "1072 remaining and opt-in",
    ),
    "http/limits": (
        DIAG + "output_limit_precedence_is_reported_without_changing_it",
        "requested and effective limits",
    ),
    "http/invalid-options": (DIAG + "bad_diagnostics_are_request_errors", INVALID),
    "http/profile": (
        DIAG + "capabilities_do_not_depend_on_load_or_profile",
        "two synthetic profiles and load states",
    ),
    "http/routes": (
        DIAG + "unsupported_routes_and_ignored_metadata",
        "404 unsupported paths, accept metadata",
    ),
    "http/ack": (
        DIAG + "acknowledge_before_any_prefill_and_failure_after_headers",
        "ack before prefill, terminal SSE error",
    ),
    "http/early": (
        DIAG + "worker_failure_before_headers_is_an_http_error",
        "503 unavailable_error/api_error",
    ),
    "http/queue": (
        "admission_survives_stream_headers_and_disconnect",
        "503 unavailable_error/api_error Retry-After 1",
    ),
    "http/unload": (
        "progress::load_failure_and_unload_preserve_capacity_without_occupying_slots",
        "unload and capacity",
    ),
    "http/progress": (
        "progress::progress_is_live_and_belongs_to_the_running_job",
        "request-local live counters",
    ),
    "http/continuation": (
        "reasoning::reasoning_continuation_counts_only_new_tokens",
        "new reasoning only",
    ),
    **{
        "http/" + k: (DIAG + "unsupported_" + k, INVALID)
        for k in ("logprobs", "top_logprobs", "logit_bias")
    },
}


def fixtures(root, out, write_lines):
    rows = [
        {"id": key, "test": name, "expected": expected}
        for key, (name, expected) in CHECKS.items()
    ]
    run = subprocess.run(
        [
            "cargo",
            "test",
            "--release",
            "--locked",
            "-p",
            "server",
            "--lib",
            "--test",
            "http",
            "--",
            "--exact",
            "--color",
            "never",
            *(row["test"] for row in rows),
        ],
        cwd=root,
        check=False,
        env=dict(os.environ, AMD_ENGINE_MODEL=str(out / "no-weights")),
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    (out / "fixture.log").write_text(run.stdout)
    passed = Counter(re.findall(r"^test (\S+) \.\.\. ok$", run.stdout, re.MULTILINE))
    results = []
    for row in rows:
        status = (
            "EXPECTED_REJECT"
            if row["expected"].startswith(("400 ", "503 "))
            else "PASS"
        )
        if passed[row["test"]] != 1:
            status = "FAIL"
        results.append(
            dict(row, status=status, level="fixture", evidence="fixture.log")
        )
    write_lines(out / "fixture-results.jsonl", results)
    require(
        not run.returncode and passed == Counter(r["test"] for r in rows),
        "missing or failed fixtures",
        out / "fixture.log",
    )
    print(f"{len(rows)} focused fixtures passed", flush=True)
