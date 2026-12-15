"""Verify that a single ignored engine test actually ran the requested profile."""
import json
import re

CASES = {
    "upload": "upload_and_verify_all",
    "upload-text": "upload_and_verify_all",
    "mv-cols": "mv_cols",
    "moe-reference": "moe_vs_reference",
    "moe-cols": "moe_cols",
    "window": "window_vs_steps",
}


def command(a, env, meta):
    mtp = a.phase != "upload-text"
    meta["mtp_weights"] = mtp
    env.update(TEST_MTP_WEIGHTS=str(int(mtp)), WIN_N="2400")
    env.pop("WIN_ONES", None)
    return [a.load_test, "--ignored", "--exact", CASES[a.phase], "--nocapture"]


def validate(a, text, meta):
    if "test result: ok. 1 passed" not in text or f"test {CASES[a.phase]} ... ok" not in text:
        raise ValueError("the requested engine test did not pass")
    selected = re.search(
        r"^placement auto=(true|false) mtp=(true|false) layers=(\[[^]]*\]) cap=(\S+) "
        r"ctx=(\d+) q8=true chunk=(\d+) snapshot=(.*) peak=(\[.*\])$", text, re.M)
    if not selected:
        raise ValueError("missing Q8 placement report")
    auto, mtp, ids, cap, ctx, chunk, snapshot, peak = selected.groups()
    expected_cap = f"Some({a.cap_mib << 20})" if a.cap_mib else "None"
    if ((auto == "true") != (a.profile == "auto") or (mtp == "true") != meta["mtp_weights"]
            or cap != expected_cap or (int(ctx), int(chunk)) != (a.ctx, a.chunk)):
        raise ValueError("unexpected test profile")
    layers = json.loads(ids)
    order = list(map(int, a.order.split(","))) if a.order else list(range(40))
    count = len(layers) if a.profile == "auto" else a.layers or 0
    if layers != order[:count]:
        raise ValueError("unexpected test placement")
    actual = re.search(r"^actual device=(\d+) bar=(\d+) host=(\d+)$", text, re.M)
    if not actual:
        raise ValueError("missing actual weight bytes")
    weights = dict(zip(("device", "bar", "host"), map(int, actual.groups())))
    meta.update(layers=layers, plan=dict(snapshot=snapshot, need=json.loads(peak), weights=weights,
                                        ctx=a.ctx, chunk=a.chunk, kv="q8_0"))
    if a.phase.startswith("upload"):
        n = 911 if meta["mtp_weights"] else 881
        if not re.search(rf"^verified {n} tensors, .*mismatches \[\]$", text, re.M):
            raise ValueError("upload verification incomplete")
        meta["tensors"] = n
    if a.phase == "window":
        if not re.search(r"^2400 tokens: .* [1-9]\d* rejected .*positions differing from plain decoding: 0$", text, re.M):
            raise ValueError("missing rejection and window parity evidence")
        meta["comparison"] = dict(equal=True, tokens=2400)
