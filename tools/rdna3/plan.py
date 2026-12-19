"""Exercise the server's admission code using synthetic heaps. Never opens Vulkan."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
from datetime import datetime, timezone

from manifest import command, digest

GIB = 1 << 30


def heap(index, gib):
    return dict(index=index, size=gib * GIB, budget=gib * GIB, usage=0)


def fixture(shared):
    return dict(name="synthetic", ram=56 * GIB, device=heap(0, 24 if shared else 23),
                bar=heap(0, 24) if shared else heap(1, 1), host=heap(2, 32))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--server", type=Path, default=Path("target/release/crimson-server"))
    parser.add_argument("--model", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--mmproj", type=Path, help="exercise the installed vision projector")
    parser.add_argument("--snapshot", type=Path, help="also replay a recorded raw heap snapshot")
    parser.add_argument("--order", type=Path, help="order.py JSON for fixed-count placement controls")
    args = parser.parse_args()
    base = [str(args.server), "--print-plan", "--device", "absent"]
    profile = json.loads(args.order.read_text()) if args.order else None
    if args.model:
        base += ["--model", str(args.model)]
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("KV_", "PF_", "AMD_ENGINE_NGRAM", "AMD_ENGINE_NO_WMMA",
                                "AMD_ENGINE_VRAM_CAP_MIB", "AMD_ENGINE_DEVICE_KEEP_MIB"))}
    env.update(PF_MAX_TOK="1024", PF_F16="f16")
    meta = dict(source="simulation", git=command("git", "rev-parse", "HEAD"),
                binary_sha256=digest(args.server),
                order_source=profile["profile_sha256"] if profile else None)
    with tempfile.TemporaryDirectory() as temp, args.out.open("x") as out:
        path = Path(temp) / "heap.json"

        def run(case, variant, snap, flags, expected, ctx=65536, spec=0, kv="q8",
                chunk=1024, overrides=None, diagnostic=None):
            path.write_text(json.dumps(snap))
            cmd = base + ["--ctx", str(ctx), "--spec", str(spec), "--kv", kv,
                          "--heap-snapshot", str(path)] + flags
            settings = dict(env, PF_MAX_TOK=str(chunk))
            settings.update(overrides or {})
            r = subprocess.run(cmd, capture_output=True, text=True, env=settings)
            plan = json.loads(r.stdout) if r.stdout else None
            if expected is None:
                expected = plan["fits"]
            ok = r.returncode == (0 if expected else 2) and (
                (plan is not None and plan["fits"] == expected) or
                (not expected and not plan and (diagnostic or "snapshot requires") in r.stderr))
            if plan and expected:
                ok &= (plan["kv"], plan["chunk"], plan["spec"]) == (kv, chunk, spec)
            print(json.dumps(dict(**meta, case=case, variant=variant, ctx=ctx, spec=spec, flags=flags,
                                  kv=kv, chunk=chunk, overrides=overrides,
                                  time=datetime.now(timezone.utc).isoformat(), expected_fit=expected,
                                  matched=ok, plan=plan, error=None if plan else r.stderr.strip())),
                  file=out, flush=True)
            if not ok:
                raise RuntimeError(f"{case}/{variant} unexpected result: {r.stdout} {r.stderr}")
            return plan

        auto = ["--auto-host-experts"]
        for shared in (False, True):
            layout = "shared" if shared else "split"
            snap = fixture(shared)
            a = run("CPU-03", layout, snap, auto, True)
            # --spec 0 skips the 30 draft tensors of the stock model.
            if a["layers"] or a["tensors"] != 881:
                raise ValueError("unexpected full-card plan")
            for gib, n in [(20, 12), (16, 22)]:
                cap = ["--vram-cap-mib", str(gib * 1024)]
                case = f"C{gib}-01"
                # Without the draft block this fixture fits in 20 GiB without spilling.
                fits_device = gib == 20
                run(case, layout + "-none", snap, cap, fits_device)
                arm = run(case, layout + "-manual", snap,
                          cap + ["--host-expert-layers", str(n)], True)
                b = run(case, layout + "-auto", snap, cap + auto, True)
                if arm["layers"] != list(range(n)) or (not b["layers"]) != fits_device:
                    raise ValueError("layer selection changed")
                if b["snapshot"]["host"] != a["snapshot"]["host"]:
                    raise ValueError("cap modified host budget")
                run(case, layout + "-draft-none", snap, cap, False, spec=2)
                draft = run(case, layout + "-draft-auto", snap, cap + auto, True, spec=2)
                if draft["tensors"] != 911 or not draft["layers"]:
                    raise ValueError("unexpected full-draft plan")
                if profile:
                    order = profile["order"]
                    flags = cap + ["--host-expert-layers", str(n),
                                   "--spill-order", ",".join(map(str, order))]
                    sorted_arm = run("CPU-02", f"{layout}-{gib}-ordered", snap, flags, True)
                    if sorted_arm["layers"] != order[:n] or sorted_arm["weights"] != arm["weights"]:
                        raise ValueError("fixed-count placement did not preserve weight bytes")
                for ctx in (98304, 131072, 262144):
                    run("CPU-06", f"{layout}-{gib}", snap, cap + auto, True, ctx)
        snap = fixture(False)
        snap["name"] = "AMD Radeon RX 7800 XT (RADV NAVI32)"
        snap["device"] = heap(0, 16)
        snap["device"]["usage"] = 2 * GIB
        for mib in (22528, 26112):
            snap["ram"] = mib << 20
            low = run("CPU-05", f"limited-ram-{mib}", snap, auto, True)
            if low["buffers"]["park_target"] >= 4 * GIB or low["need"]["ram"] > snap["ram"]:
                raise ValueError("optional parking did not shrink")
        snap["ram"] = 56 * GIB
        snap["host"] = heap(2, 10)
        snap["device"]["usage"] = 3 * GIB
        low = run("CPU-05", "limited-host", snap, auto, True)
        if low["buffers"]["park_target"] or low["buffers"]["checkpoints"]:
            raise ValueError("optional caches consume the host reserve")
        snap = fixture(False)
        snap["name"] = "AMD Radeon RX 7900 XTX (RADV NAVI31)"
        snap["device"]["usage"] = 6 * GIB
        run("CPU-05", "busy-xtx", snap, auto, False, ctx=131072, spec=2)
        run("CPU-05", "capped-xtx", snap, auto + ["--vram-cap-mib", "20480"], True)
        snap = fixture(False)
        snap["host"]["budget"] = 7498 * GIB // 1000
        run("CPU-05", "low-host", snap, ["--host-expert-layers", "22", "--host-cache-budget", "1"], False)
        del snap["host"]["budget"]
        run("CPU-04", "missing-budget", snap, auto, False)
        snap = fixture(True)
        for option, value, msg in (("--host-expert-layers", "0", "use either"),
                                    ("--vram-cap-mib", "17592186044416", "positive MiB"),
                                    ("--spill-order", "0,0", "duplicate layer")):
            run("CPU-04", option, snap, auto + [option, value], False, diagnostic=msg)
        for name, value in [("KV_HOT", "3"), ("KV_SLOTS", "2049"), ("KV_SLOTS", "131072")]:
            run("CPU-06", "invalid-ring", snap, auto, False, ctx=262144,
                overrides={name: value}, diagnostic=name)
        if args.mmproj:
            for ctx in (65536, 98304, 131072, 262144):
                for seqs in (1, 2):
                    for kv in ("q8", "f16"):
                        for chunk in (1024, 2048):
                            flags = auto + ["--mmproj", str(args.mmproj), "--seqs", str(seqs)]
                            if ctx == 262144:
                                flags += ["--kv-hot", "65536"]
                            a = run("CPU-06", f"vision-{seqs}", snap, flags, True, ctx,
                                    kv=kv, chunk=chunk)
                            cells = ctx if ctx == 262144 else ctx // seqs
                            if a["seqs"] != seqs or a["ctx"] != cells or not a["buffers"]["vision_host"]:
                                raise ValueError("projector or sequence geometry changed")
        if args.snapshot:
            snap = json.loads(args.snapshot.read_text())
            for spec in (0, 2):
                for cap in (None, 20480, 16384):
                    flags = [] if cap is None else ["--vram-cap-mib", str(cap)]
                    run("CPU-03", f"replay-{cap}", snap, auto + flags, None, spec=spec)



if __name__ == "__main__":
    main()
