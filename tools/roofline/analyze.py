"""Build RF reports offline from a schema 1 manifest of completed local runs."""

import argparse
import json
import sys
import tempfile
from hashlib import sha256
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import plots
from reports import aggregate, ceilings, overhead, write_csv
from trace_input import endpoint, parse, validate, verify_manifest
from trace_rows import chunk_rows, metadata


def build(manifest, out, calibration=None):
    info = json.loads(manifest.read_text())
    verify_manifest(info)
    root = manifest.parent
    calibration = calibration or root / "calibration/ceilings.jsonl"
    limits, local = ceilings(calibration, info["device"], info)
    shaders = {}
    if info.get("shader_keys"):
        raw = (root / info["shader_manifest"]).read_bytes()
        if sha256(raw).hexdigest() != info["shader_manifest_sha256"]:
            raise ValueError("shader manifest checksum")
        by_name = json.loads(raw)
        for key, entry in json.loads((root / info["shader_keys"]).read_text()).items():
            if by_name[entry["name"]] != entry["sha256"]:
                raise ValueError("shader key mismatch")
            shaders[key] = entry["sha256"]
    runs, depth, kernels, ranking, families = [], [], [], [], []
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out) as folder:
        tmp = Path(folder)
        with (tmp / "samples.jsonl").open("w") as samples:

            def emit(row):
                samples.write(
                    json.dumps(row, separators=(",", ":"), allow_nan=False) + "\n"
                )

            for run in info["runs"]:
                meta = metadata(run)
                end = endpoint(root / run["client"], run)
                emit(
                    dict(
                        meta,
                        scope="endpoint",
                        family="request",
                        start_pos=0,
                        end_pos=run["prompt_tokens"],
                        tokens=run["prompt_tokens"],
                        time_source="server_and_client",
                        memory="mixed",
                        **end,
                    )
                )
                events = parse(root / run["server_log"])
                validate(events, run, info)
                data, bands, variants, groups, broad = aggregate(
                    run,
                    events,
                    emit,
                    local,
                    lambda items, meta=meta: chunk_rows(meta, items, shaders),
                )
                data.update(end, run_id=run["run_id"], spec_depth=run.get("spec"))
                for k in (
                    "device",
                    "sha",
                    "mode",
                    "ctx",
                    "hot",
                    "chunk",
                    "batch",
                    "stage",
                    "prompt_tokens",
                    "driver_events",
                    "vram_mib",
                    "gtt_mib",
                    "power_uw",
                    "min_available_mib",
                    "core_hz",
                    "memory_hz",
                    "junction_mc",
                    "startup_ms",
                ):
                    data[k] = run.get(k)
                runs.append(data)
                depth.extend(bands)
                kernels.extend(variants)
                ranking.extend(groups)
                families.extend(broad)
        overhead(runs)
        for name, rows in (
            ("runs", runs),
            ("depth", depth),
            ("kernel-summary", kernels),
            ("groups", ranking),
            ("families", families),
            ("ceilings", limits),
        ):
            write_csv(tmp / (name + ".csv"), rows)
        plots.render(tmp, info["device"], kernels, depth, local)
        for f in tmp.iterdir():
            f.replace(out / f.name)
    return runs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--calibration", type=Path)
    args = parser.parse_args()
    if args.calibration and not args.calibration.is_file():
        parser.error("calibration JSONL missing")
    runs = build(args.manifest, args.out or args.manifest.parent, args.calibration)
    for r in runs:
        print(
            r["run_id"],
            f"{r['prompt_ms'] / 1000:.3f}s prompt",
            f"{r['prompt_tps']:.2f} tok/s",
            r.get("gpu_coverage", "no GPU times"),
            f"{r['gpu_s']:.3f}s GPU" if r.get("gpu_s") else "",
        )


if __name__ == "__main__":
    main()
