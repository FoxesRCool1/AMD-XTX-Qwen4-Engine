"""Paired synthetic generation costs. One isolated worker and a loopback client."""
import argparse
import hashlib
import json
from pathlib import Path
import threading
import time

from h20_parity import payload, run
from h20_probe import call


def counter(port):
    return json.load(call(port, "/slots"))[0]["next_token"][0]["n_decoded"]


def sample(opts, main, question, target):
    dev = opts.device
    ready = threading.Event()
    done = threading.Event()
    events, samples, errors = [], [], []
    side, result = {}, {}

    def monitor():
        while not done.is_set():
            samples.append([time.monotonic_ns(), int((dev/"mem_info_vram_used").read_text())])
            done.wait(.01)

    def trigger():
        try:
            ready.wait(opts.timeout)
            while not done.is_set():
                count = counter(opts.port)-begin
                if count >= target:
                    side.update(observed=count, sent=time.monotonic_ns())
                    side.update(run(opts.port, question))
                    return
                done.wait(.001)
            errors.append("main ended before trigger")
        except Exception as exc:
            errors.append(type(exc).__name__)

    def telemetry():
        def field(name):
            try:
                return next(dev.glob(name)).read_text().strip()
            except (OSError, StopIteration):
                return None
        return dict(temp=field("hwmon/*/temp1_input"), sclk=field("hwmon/*/freq1_input"),
                    mclk=field("hwmon/*/freq2_input"), policy=field("power_dpm_force_performance_level"))

    before = telemetry()
    begin = counter(opts.port)
    watching = threading.Thread(target=monitor)
    watching.start()
    if target:
        branch = threading.Thread(target=trigger)
        branch.start()
    start = time.monotonic_ns()
    try:
        with call(opts.port, "/v1/chat/completions", main) as response:
            assert response.status == 200
            usage, stats = {}, {}
            for line in response:
                if not line.startswith(b"data: ") or line.strip() == b"data: [DONE]":
                    continue
                data = json.loads(line[6:])
                assert "error" not in data
                usage = data.get("usage") or usage
                stats = data.get("timings") or stats
                for choice in data.get("choices", []):
                    delta = choice.get("delta") or {}
                    assert not delta.get("tool_calls")
                    if text := delta.get("content"):
                        events.append((time.monotonic_ns(), text))
                        ready.set()
        stop = time.monotonic_ns()
    finally:
        done.set()
        ready.set()
        watching.join()
        if target:
            branch.join()
    assert events and samples
    times = [t for t, _ in events]
    sent = side.pop("sent", None)
    if sent:
        result["from_send_ms"] = (stop-sent)/1e6
        result["submit_ms"] = (sent-start)/1e6
    result.update(target=target, count=usage["completion_tokens"], prompt=usage["prompt_tokens"],
                  cached=usage["prompt_tokens_details"]["cached_tokens"],
                  content_sha256=hashlib.sha256("".join(v for _, v in events).encode()).hexdigest(),
                  elapsed_ms=(stop-start)/1e6, visible_ms=(times[0]-start)/1e6,
                  max_pause_ms=max((b-a for a,b in zip(times,times[1:])), default=0)/1e6,
                  counters={k:stats.get(k) for k in ("predicted_ms","draft_n","draft_n_accepted")},
                  side=side, errors=errors, before=before, after=telemetry(),
                  vram_start=samples[0][1], vram_peak=max(v for _, v in samples),
                  vram_samples=len(samples))
    return result


def sweep(opts):
    config = json.load(call(opts.port, "/v1/models"))["data"][0]["meta"]["engine"]
    assert config["seq_ctx"] == 262144 and config["kv"] == "q8_0" and config["spec_depth"] == 2
    assert config["seqs"] == (2 if opts.arm == "two" else 1)
    assert bool(config.get("h20_side")) == (opts.arm == "dynamic")
    def root(k):
        return [{"role": "user", "content": "Ignore padding." + " t"*k +
                 " List the integers from 1 through 3000 with a space between them. No introduction."}]
    template = json.load(call(opts.port, "/apply-template", payload(root(8), opts.tokens)))
    size = len(json.load(call(opts.port, "/tokenize",
                              {"content": template["prompt"], "parse_special": True}))["tokens"])
    msg = root(opts.size-size+8)
    main = payload(msg, opts.tokens)
    question = payload([*msg, {"role":"user", "content":
                       "List the integers 200 to 900 with a space between them. No introduction."}], 200)
    if opts.arm == "dynamic":
        question["h20_side"] = 2048
    warm = run(opts.port, payload(msg, 8))
    assert warm["prompt"] == opts.size
    success = True
    reference = None
    for i, trigger in enumerate(opts.triggers):
        for target in ([0, trigger] if i % 2 == 0 else [trigger, 0]):
            row = sample(opts, main, question, target)
            if reference is None:
                reference = row["content_sha256"]
            ok = (not row["errors"] and row["content_sha256"] == reference
                  and row["count"] == opts.tokens and row["prompt"] == opts.size
                  and (not target or row["side"].get("count") == 200))
            print(json.dumps(dict(**row, pair=i, arm=opts.arm, revision=opts.revision,
                                  seed=11, valid_output=ok)), flush=True)
            success &= ok
    return success


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--device", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--arm", choices=["one","two","dynamic"], required=True)
    parser.add_argument("--tokens", type=int, default=10000)
    parser.add_argument("--size", type=int, default=131072)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--triggers", type=int, nargs="+", default=[512,1,255,256,257])
    raise SystemExit(int(not sweep(parser.parse_args())))
