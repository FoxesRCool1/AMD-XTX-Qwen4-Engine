"""One resident worker. Compare generated content and count with and without a live fork."""
import argparse
import hashlib
import json
import time
from h20_probe import call


def payload(messages, count):
    return {"model": "amd-engine", "messages": messages, "max_tokens": count, "seed": 11,
            "stream": True, "stream_options": {"include_usage": True},
            "chat_template_kwargs": {"enable_thinking": False},
            "metadata": {"session_id": "h20-synthetic-parity", "branch_id": "main"}}


def run(port, body, on_text=None):
    start = time.monotonic_ns()
    response = call(port, "/v1/chat/completions", body)
    if response.status != 200:
        raise RuntimeError(f"HTTP {response.status} {response.read(300)}")
    output, ttft, usage, timings, reason = [], None, {}, {}, None
    for line in response:
        if not line.startswith(b"data: "):
            continue
        if line.strip() == b"data: [DONE]":
            break
        event = json.loads(line[6:])
        if event.get("error"):
            raise RuntimeError(str(event["error"])[:300])
        for choice in event.get("choices", []):
            reason = choice.get("finish_reason") or reason
            delta = choice.get("delta") or {}
            if delta.get("tool_calls"):
                raise RuntimeError("unexpected tool call")
            text = delta.get("content") or ""
            output.append(text)
            if ttft is None and text.strip():
                ttft = (time.monotonic_ns() - start) / 1e6
                if on_text:
                    on_text()
        usage = event.get("usage") or usage
        timings = event.get("timings") or timings
    elapsed = (time.monotonic_ns() - start) / 1e6
    if ttft is None or reason not in ("stop", "length") or not usage:
        raise RuntimeError("incomplete stream")
    return dict(content_sha256=hashlib.sha256("".join(output).encode()).hexdigest(),
                count=usage["completion_tokens"], reason=reason, elapsed_ms=elapsed,
                visible_ms=ttft, prompt=usage["prompt_tokens"],
                cached=usage["prompt_tokens_details"]["cached_tokens"],
                branch=timings.get("h20"))


def parity(port, n):
    def messages(k):
        return [{"role": "user", "content": "Ignore padding." + " t"*k +
                 " List the integers from 1 through 200 with a space between them. No introduction."}]

    short = payload(messages(8), 128)
    prompt = json.load(call(port, "/apply-template", short))["prompt"]
    preview = json.load(call(port, "/tokenize", {"content": prompt, "parse_special": True}))
    msgs = messages(n - len(preview["tokens"]) + 8)
    main = payload(msgs, 128)
    side = payload([*msgs, {"role": "user", "content":
                    "What is Q8 quantization? Answer only this question in one short sentence."}], 64)
    rows = {}
    def sample(name, req, callback=None):
        rows[name] = run(port, req, callback)
        print(json.dumps({"case": name, "size": n, **rows[name]}), flush=True)

    sample("warm", main)
    assert rows["warm"]["prompt"] == n, "unexpected prompt length"
    sample("solo", main)
    sample("overlap", main, lambda: sample("branch", dict(side, h20_side=2048)))
    sample("resume", main)
    # This cold control intentionally runs last because it can displace the prior sequence.
    sample("independent", dict(side, cache_prompt=False))
    def equal(*keys):
        return len({(rows[k]["content_sha256"], rows[k]["count"], rows[k]["reason"]) for k in keys}) == 1
    stats = rows["branch"]["branch"]
    verdict = dict(main_equal=equal("solo", "overlap", "resume"),
                   side_equal=equal("branch", "independent"),
                   main_advanced=bool(stats and stats["main_end"] > stats["main_start"]),
                   main_retained=rows["resume"]["cached"] >= n-2048,
                   shared=rows["branch"]["cached"] >= n-2048,
                   cold=rows["independent"]["cached"] == 0)
    print(json.dumps({"case": "verdict", "size": n, **verdict}), flush=True)
    return all(verdict.values())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--size", type=int, default=4096, choices=[4096, 32768, 131072])
    args = parser.parse_args()
    raise SystemExit(int(not parity(args.port, args.size)))
