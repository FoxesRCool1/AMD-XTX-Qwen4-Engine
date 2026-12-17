"""Verify cancellation, resource recovery and main replay on an isolated local worker."""
import argparse
import json
import time
from pathlib import Path

from h20_parity import payload, run
from h20_probe import call


def memory(args):
    status = Path(f"/proc/{args.pid}/status").read_text().splitlines()
    rss = next(line for line in status if line.startswith("VmRSS:"))
    return {"rss": int(rss.split()[1])*1024, "vram": int(args.vram.read_text())}


def cancel(port, body):
    # Close only after actual text. A response which reaches EOS before
    # the server sees the disconnect must fail the cancellation check.
    with call(port, "/v1/chat/completions", body) as response:
        assert response.status == 200, response.status
        for line in response:
            if line.startswith(b"data: ") and line.strip() != b"data: [DONE]":
                for choice in json.loads(line[6:]).get("choices", []):
                    delta = choice.get("delta") or {}
                    assert not delta.get("tool_calls")
                    if (delta.get("content") or "").strip():
                        return
    raise RuntimeError("no text before disconnect")


def released(log):
    deadline = time.monotonic() + 15
    line = ""
    while time.monotonic() < deadline:
        # A regular file can return a partial line while the worker is writing it.
        part = log.readline()
        if not part:
            time.sleep(.005)
            continue
        line += part
        if not line.endswith("\n"):
            continue
        if line.startswith("h20: "):
            fields = dict(v.split("=", 1) for v in line[5:].split())
            cancelled = fields.pop("cancelled", None)
            if cancelled not in ("true", "false"):
                raise ValueError("invalid cancellation flag")
            return dict(cancelled=cancelled == "true", **{k: int(v) for k, v in fields.items()})
        line = ""
    raise TimeoutError("no side lease release")


def questions(args, main, reference):
    """E36 control on a server with no feedback channel. Complete every stream."""
    proc = Path("/proc") / str(args.pid) / "task"
    baseline = None
    with args.log.open() as log:
        log.seek(0, 2)
        for i in range(-5, args.cycles):
            question = f"What is {i + 100} plus one? Reply only with the number."
            turn = {"role": "user", "content": question}
            body = dict(payload([*main["messages"], turn], 16), h20_side=2048)
            answer = run(args.port, body)
            row = released(log)
            children = {
                pid
                for path in proc.glob("*/children")
                for pid in path.read_text().split()
            }
            after = row["device_after"], row["buffers_after"]
            if baseline is None:
                baseline = after
            ok = (
                not children
                and not row["cancelled"]
                and row["released_pages"] > 0
                and (row["device_before"], row["buffers_before"]) == after == baseline
                and answer["reason"] == "stop"
                and answer["cached"] >= args.size - 2048
            )
            print(
                json.dumps(
                    {
                        "index": i,
                        "warmup": i < 0,
                        "size": args.size,
                        "mode": "short",
                        "revision": args.revision,
                        "spec": args.spec,
                        "feedback": False,
                        "children": len(children),
                        "tokens": answer["count"],
                        "ok": ok,
                        "elapsed_ms": answer["elapsed_ms"],
                        **memory(args),
                        **row,
                    }
                ),
                flush=True,
            )
            assert ok, i
    resume = run(args.port, main)
    equal = all(
        resume[k] == reference[k] for k in ("content_sha256", "count", "reason")
    )
    print(json.dumps(dict(mode="resume", equal=equal, **resume)), flush=True)
    return equal and resume["cached"] >= args.size - 2048


def stress(args):
    def messages(k):
        return [{"role": "user", "content": "Ignore padding." + " t"*k + " Reply only OK."}]

    def length(body):
        text = json.load(call(args.port, "/apply-template", body))["prompt"]
        return len(json.load(call(args.port, "/tokenize",
                                  {"content": text, "parse_special": True}))["tokens"])

    main = payload(messages(args.size - length(payload(messages(8), 8)) + 8), 8)
    warm = run(args.port, main)
    assert warm["prompt"] == args.size
    reference = run(args.port, main)
    if args.questions:
        return questions(args, main, reference)
    template = " List all integers 1 through 900, separated by spaces. No introduction."
    def side(k):
        turn = {"role": "user", "content": "Ignore padding." + " x"*k + template}
        return dict(payload([*main["messages"], turn], 500), h20_side=2048)
    request = side(100 - (length(side(8)) - args.size) + 8)
    assert length(request) == args.size + 100
    ok = True
    with args.log.open() as log:
        log.seek(0, 2)
        for i in range(-5, args.cycles + 1):
            row = {"index": i, "size": args.size, "revision": args.revision, "spec": args.spec,
                   "warmup": i < 0, "mode": "complete" if i == args.cycles else "cancel"}
            if i == args.cycles:
                complete = run(args.port, request)
                row.update(tokens=complete["count"], content_sha256=complete["content_sha256"])
            else:
                cancel(args.port, request)
            row.update(released(log))
            row.update(memory(args))
            row["ok"] = (row["cancelled"] == (i != args.cycles)
                         and row["buffers_before"] == row["buffers_after"]
                         and row["device_before"] == row["device_after"]
                         and row["released_pages"] > 0
                         and row.get("tokens", 500) == 500)
            print(json.dumps(row), flush=True)
            ok &= row["ok"]
    resume = run(args.port, main)
    equal = all(resume[k] == reference[k] for k in ("content_sha256", "count", "reason"))
    print(json.dumps(dict(mode="resume", equal=equal, **resume)), flush=True)
    return ok and equal and resume["cached"] >= args.size-2048


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--pid", type=int, required=True)
    parser.add_argument("--vram", type=Path, required=True)
    parser.add_argument("--log", type=Path, required=True)
    parser.add_argument("--questions", action="store_true", help="complete short questions without feedback")
    parser.add_argument("--cycles", type=int, default=100)
    parser.add_argument("--size", type=int, default=131072)
    parser.add_argument("--spec", type=int, required=True)
    parser.add_argument("--revision", required=True)
    raise SystemExit(int(not stress(parser.parse_args())))
