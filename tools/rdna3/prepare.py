"""Compile only the reviewed, pinned XT shader sources for the isolated Rust tests."""
import hashlib
import re
import tempfile
from pathlib import Path
import subprocess
import sys

REV = "efc336d75d126bbc8bedda3201473037dfb397ee"
HASHES = {
    "mvd_q8_0_gu": "f69528bfd184aae717639bd28e9e23dc259d53963607f6dd20af313f73078413",
    "mvd_q6_k": "68140f92b4df950ea4fb81c7ce24b2435d12b20000777ba0112751728bf55934",
    "moe_route_fast": "a558ade1efd174d283bc619f06cf5f3fb997eb935ffa952ddcef2468c4a84a51",
    "hc_down_q8_0_fast": "e512f7a3bef21ab8ad24dfde02d25c5af7d0fe78aef0a5f755edc117a2fcdd66",
    "gdn_delta_win_fast": "902349d062105d78f1e8d3c3e171ce6a436d00b5e7c116216a7da2e8067023a5",
}


def aligned(source):
    # The 34- and 210-byte block strides do not guarantee 4-byte alignment.
    # Preserve the address and bit layout, using only legal 16-bit scalar loads.
    helper = """
uint read32(uint64_t a) {
    return uint(W16(a).v[0]) | (uint(W16(a).v[1]) << 16);
}
uvec2 read2(uint64_t a) { return uvec2(read32(a), read32(a + 4ul)); }
uvec4 read4(uint64_t a) { return uvec4(read2(a), read2(a + 8ul)); }
"""
    text = re.sub(r"layout.*readonly buffer U32V[24]A2 .*", helper, source)
    return re.sub(r"U32V([24])A2\((.*?)\)\.v\[0\]", r"read\1(\2)", text)


def main():
    root = Path(__file__).resolve().parents[2]
    out = root / "target/rdna3-probes"
    out.mkdir(parents=True, exist_ok=True)
    for name, digest in HASHES.items():
        path = Path(sys.argv[1]) / "kernels" / (name + ".comp")
        data = (path.read_text().rstrip() + "\n").encode()
        if hashlib.sha256(data).hexdigest() != digest:
            raise SystemExit(f"Unexpected {path}, use XT revision {REV}")
        with tempfile.TemporaryDirectory(dir=out) as d:
            source = Path(d) / (name + ".comp")
            spv = out / (name + ".spv")
            for text in dict.fromkeys([data.decode(), aligned(data.decode())]):
                source.write_text(text)
                tmp = source.with_suffix(".spv")
                subprocess.run(["glslangValidator", "--target-env", "vulkan1.3", "-V",
                                f"-I{root / 'kernels/inc'}", source, "-o", tmp], check=True)
                result = subprocess.run(["spirv-val", "--target-env", "vulkan1.3",
                                         "--scalar-block-layout", tmp], capture_output=True)
                if result.returncode:
                    print(name, result.stderr.decode())
                    if b"PhysicalStorageBuffer64-06314" not in result.stderr:
                        raise SystemExit("Unrecognised validation failure")
                    continue
                tmp.replace(spv)
                break
            else:
                raise SystemExit(f"No valid variant for {name}")
        print(name, hashlib.sha256(spv.read_bytes()).hexdigest())


if __name__ == "__main__":
    main()
