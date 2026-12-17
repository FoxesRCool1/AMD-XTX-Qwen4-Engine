"""Verify exact private-token limits and refusal recovery on one isolated worker."""
import argparse
import json

from h20_parity import payload, run


def check(port, sweep=False, output=16):
    root = [{"role": "user", "content": "Ignore padding." + " t" * 4096 + " Say OK."}]
    main = payload(root, 12)
    control = run(port, main)
    assert control["prompt"] >= 4096

    def request(n, limit, instruction=" Reply only OK."):
        body = payload([*root, {"role": "user", "content":
                       "Ignore padding." + " z" * n + instruction}], 16)
        return dict(body, h20_side=limit)

    def emit(**fields):
        print(json.dumps(fields), flush=True)

    def rejected(body, reason):
        try:
            run(port, body)
        except RuntimeError as err:
            if reason not in str(err):
                raise
            return True
        return False

    first = run(port, request(8, 2048))
    fork = first["branch"]["fork"]
    overhead = first["prompt"] - fork - 8 + 16
    alien = request(8, 2048)
    alien["metadata"]["session_id"] = "different-synthetic-session"
    assert rejected(alien, "another session")
    emit(case="foreign_owner", refused=True)
    for limit in (2048, 4096):
        n = limit - overhead
        probe = request(n, limit)
        result = run(port, probe)
        assert result["cached"] == fork and result["prompt"] - fork + 16 == limit
        assert result["branch"]["private_bytes"] >= first["branch"]["private_bytes"]
        emit(case="at_limit", limit=limit, private=result["branch"]["private_bytes"],
             input=result["prompt"]-fork, reserve=16, copied=result["branch"]["copied_bytes"])
        assert rejected(request(n+1, limit), f"exceeds {limit} positions")
        # A refusal must neither evict Main nor poison the next valid branch.
        valid = run(port, request(8, 2048))
        assert valid["cached"] == fork and valid["content_sha256"] == first["content_sha256"]
        assert valid["branch"]["device_after"] == first["branch"]["device_after"]
        emit(case="overflow", limit=limit, refused=True, recovered=True)
    if sweep:
        # Use the actual prompt and a full decode reserve. Short natural
        # answers alone do not reach the allocation boundaries.
        instruction = " List the integers from 1 through 3000 with a space between them. No introduction."
        sample = run(port, request(8, 2048, instruction))
        overhead = sample["prompt"] - fork - 8 + output
        sizes = {}
        failures = []
        for boundary in (512, 768, 2048, 4096):
            limit = max(boundary, 2048)
            for total in (boundary - 1, boundary, boundary + 1):
                body = request(total - overhead, limit, instruction)
                body["max_tokens"] = output
                try:
                    if total > limit:
                        ok = rejected(body, f"exceeds {limit} positions")
                        emit(case="growth", boundary=boundary, total=total, limit=limit,
                             refused=ok, ok=ok)
                    else:
                        row = run(port, body)
                        detail = row["branch"]
                        sizes[total] = detail["private_bytes"]
                        actual = row["prompt"] - fork + row["count"]
                        ok = (actual == total and row["count"] == output and row["cached"] == fork
                              and detail["device_after"] == first["branch"]["device_after"])
                        emit(case="growth", boundary=boundary, total=total, limit=limit,
                             actual=actual, cached=row["cached"], output=row["count"],
                             private=sizes[total], device_after=detail["device_after"],
                             copied=detail["copied_bytes"], ok=ok)
                except RuntimeError as err:
                    ok = False
                    emit(case="growth", boundary=boundary, total=total, limit=limit,
                         ok=False, error=str(err)[:160])
                if not ok:
                    failures.append(total)
    final = run(port, main)
    assert final["content_sha256"] == control["content_sha256"]
    assert final["cached"] == control["prompt"] - 1
    emit(case="main", retained=final["cached"], equal=True)
    if sweep:
        # Whole pages also include alignment padding and recorded lookahead.
        # Compare actual committed positions separately from allocated bytes.
        assert not failures, failures
        assert sizes[511] < sizes[4096] and max(sizes.values()) < 300 * 2**20


def full(port, ctx):
    from h20_gpu import tokens

    def sized(make, n):
        body = make(n - len(tokens(port, make(8))) + 8)
        assert len(tokens(port, body)) == n
        return body

    main = sized(
        lambda k: payload(
            [
                {
                    "role": "user",
                    "content": "Ignore padding." + " t" * k + " Reply only OK.",
                }
            ],
            16,
        ),
        ctx - 256,
    )
    control = run(port, main)
    assert control["prompt"] == ctx - 256

    def side(k):
        turn = {
            "role": "user",
            "content": "Ignore padding."
            + " z" * k
            + " List all integers 1 through 200 separated by spaces. No introduction.",
        }
        return dict(payload([*main["messages"], turn], 16), h20_side=2048)

    passed = True
    for remaining in (16, 15, 0, -1, 16):
        body = sized(side, ctx - remaining)
        try:
            row = run(port, body)
            result = {"refused": False, "output": row["count"], "cached": row["cached"]}
            ok = (
                remaining == 16
                and row["count"] == remaining
                and row["branch"]
                and row["prompt"] == ctx - remaining
                and row["cached"] >= ctx - 2048
            )
        except RuntimeError as err:
            result = {
                "refused": True,
                "context_error": "exceed_context_size_error" in str(err),
            }
            ok = (
                remaining < 16
                and str(err).startswith("HTTP 400 ")
                and result["context_error"]
            )
        replay = run(port, main)
        equal = all(
            replay[k] == control[k] for k in ("content_sha256", "count", "reason")
        )
        ok = bool(ok and equal and replay["cached"] == control["prompt"] - 1)
        passed &= ok
        print(
            json.dumps(
                dict(
                    context=ctx,
                    prompt=ctx - remaining,
                    reserve=16,
                    **result,
                    main_cached=replay["cached"],
                    main_equal=equal,
                    ok=ok,
                )
            ),
            flush=True,
        )
    # Also exhaust Main itself, then try to add a user turn to that exact prefix.
    saturated = sized(
        lambda k: payload(
            [
                {
                    "role": "user",
                    "content": "Ignore padding."
                    + " t" * k
                    + " List the integers from 1 through 200"
                    " with a space between them. No introduction.",
                }
            ],
            16,
        ),
        ctx - 16,
    )
    baseline = run(port, saturated)
    assert baseline["prompt"] + baseline["count"] == ctx
    overflow = dict(
        payload(
            [
                *saturated["messages"],
                {
                    "role": "user",
                    "content": "Ignore padding." + " z" * 64 + " Reply only OK.",
                },
            ],
            16,
        ),
        h20_side=2048,
    )
    n = len(tokens(port, overflow))
    assert n > ctx
    try:
        run(port, overflow)
    except RuntimeError as err:
        assert str(err).startswith("HTTP 400 ") and "exceed_context_size_error" in str(
            err
        )
    else:
        raise AssertionError("oversized Side text accepted")
    replay = run(port, saturated)
    assert all(replay[k] == baseline[k] for k in ("content_sha256", "count", "reason"))
    assert replay["cached"] == ctx - 17
    print(
        json.dumps(
            {
                "context": ctx,
                "main_used": ctx,
                "prompt": n,
                "refused": True,
                "main_cached": replay["cached"],
                "main_equal": True,
                "ok": True,
            }
        ),
        flush=True,
    )
    assert passed, "full-context boundary failure"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--sweep", action="store_true", help="probe exact growth boundaries")
    parser.add_argument("--sweep-output", type=int, choices=[1, 16], default=16,
                        help="use 1 for fixed positions, 16 to exercise the final decode slice")
    parser.add_argument("--full", type=int, help="exercise the configured context limit")
    args = parser.parse_args()
    if args.full:
        full(args.port, args.full)
    else:
        check(args.port, args.sweep, args.sweep_output)
