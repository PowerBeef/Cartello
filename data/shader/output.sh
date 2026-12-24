#!/bin/bash
# Build the source shaders outside the checkout and compare them with the
# shipped arrays. Differences require review before updating the renderer.
set -euo pipefail
cd "$(dirname "$0")"
exec python3 - "$@" <<'PY'
import argparse
import re
import struct
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

parser = argparse.ArgumentParser()
parser.add_argument("--out", type=Path, help="Write candidate headers to this directory for review")
args = parser.parse_args()
headers = {
    "spirv.hpp": [("main.vert", "vertex_spirv"), ("main.frag", "plain_fragment_spirv")],
    "spirv_crt.hpp": [("crt-aperture.frag", "crt_fragment_spirv")],
}
with TemporaryDirectory() as scratch:
    for name, modules in headers.items():
        shipped = Path("../../parallel-rdp") / name
        header = shipped.read_text()
        for source, symbol in modules:
            match = re.search(r"uint32_t " + symbol + r"\[\]\s*=\s*\{([^}]+)\}", header)
            if not match:
                raise SystemExit(f"Missing array {symbol}")
            words = [int(x, 16) for x in re.findall(r"0x[\da-fA-F]+", match[1])]
            compiled = Path(scratch) / (source + ".spv")
            subprocess.run(["glslc", "-O", source, "--target-env=vulkan1.1", "-o", compiled], check=True)
            current = struct.pack(f"<{len(words)}I", *words)
            candidate = compiled.read_bytes()
            for data in (current, candidate):
                subprocess.run(["spirv-val", "--target-env", "vulkan1.1", "-"], input=data, check=True)
            if candidate == current:
                print(f"{source} matches the shipped shader")
                continue
            print(f"{source} validates with different bytecode. Retain the shipped version pending review.")
            values = [f"0x{n:08x}" for n, in struct.iter_unpack("<I", candidate)]
            body = ",\n\t ".join(", ".join(values[i:i+4]) for i in range(0, len(values), 4))
            header = header[:match.start(1)] + body + header[match.end(1):]
        if args.out:
            args.out.mkdir(parents=True, exist_ok=True)
            target = args.out / name
            if target.resolve() == shipped.resolve():
                raise SystemExit("Choose a separate output directory")
            target.write_text(header)
PY
