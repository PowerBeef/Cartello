"""Local comparison of aligned console captures against a cold 1x profile replay."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import statistics
import tempfile

from graphics import run

PROFILE = Path(__file__).resolve().parents[2] / "target/profile/Cartello.app"
STRIDE = 30


def digest(data):
    return hashlib.sha256(data).hexdigest()


def regions(image):
    """P6, 8-bit RGB, active VI area. Use the same integer edges as apple_readback.hpp."""
    header = re.match(rb"P6\s+([0-9]{1,5})\s+([0-9]{1,5})\s+255(?:\r\n|\n)", image)
    if not header:
        raise ValueError("Expected a binary RGB PPM without comments")
    w, h = map(int, header.groups())
    pixels = image[header.end():]
    if not (8 <= w <= 4096 and 6 <= h <= 4096 and len(pixels) == w * h * 3):
        raise ValueError("Invalid PPM dimensions or payload")
    result = bytearray()
    for row in range(6):
        top, bottom = row * h // 6, (row + 1) * h // 6
        for col in range(8):
            left, right = col * w // 8, (col + 1) * w // 8
            count = (bottom - top) * (right - left)
            for channel in range(3):
                total = sum(sum(pixels[3*(y*w+left)+channel:3*(y*w+right):3])
                            for y in range(top, bottom))
                result.append(total // count)
    return bytes(result)


def references(manifest, identity, fields):
    meta = json.loads(manifest.read_text())
    if not isinstance(meta, dict) or meta.get("source") != "n64-console":
        raise ValueError("A physical N64 capture is required")
    for key in ("console", "capture_chain", "alignment"):
        if not isinstance(meta.get(key), str) or not meta[key].strip():
            raise ValueError(f"Missing capture provenance: {key}")
    if any(meta.get(k) != v for k, v in identity.items()):
        raise ValueError("Cartridge, region, revision or controller trace mismatch")
    frames = meta.get("frames")
    if not isinstance(frames, list) or not frames:
        raise ValueError("Expected at least one aligned console frame")
    result = {}
    for frame in frames:
        field = frame["field"]
        if type(field) is not int or not 0 <= field < fields or field % STRIDE or field in result:
            raise ValueError("Invalid, duplicate or unsampled field")
        path = (manifest.parent / frame["file"]).resolve()
        if path.parent != manifest.parent.resolve() or path.suffix.lower() != ".ppm":
            raise ValueError("Keep PPM frames beside the manifest")
        if not path.is_file() or path.stat().st_size > 51_000_000:
            raise ValueError("Missing or oversized capture")
        data = path.read_bytes()
        if digest(data) != frame["sha256"]:
            raise ValueError("Console frame checksum mismatch")
        result[field] = regions(data)
    return result


def compare(reference, samples):
    if not reference:
        return {"status": "unverified", "compared": 0}
    errors = []
    for field, expected in sorted(reference.items()):
        actual = samples.get(field, b"")
        if len(actual) != 144 or len(expected) != 144:
            raise ValueError(f"Missing or incomplete measurement at field {field}")
        differences = [abs(a-b) for a, b in zip(expected, actual, strict=True)]
        errors.append(dict(field=field, mean_abs=round(statistics.mean(differences), 3),
                           max_abs=max(differences)))
    return dict(status="compared", compared=len(errors), regional_rgb_errors=errors)


def triangle_progress(samples, start, fields):
    # Only use for a known 3D sequence. A static menu can be correct.
    window = [s for s in samples if start <= s["field"] < fields]
    if len(window) < 2:
        raise ValueError("Too few post-landmark samples")
    delta = window[-1]["triangles"] - window[0]["triangles"]
    if delta <= 0:
        raise ValueError(f"Triangle submission stopped after field {start}")
    return delta


def measure(game, pad, fields, manifest=None, triangles_after=None):
    if triangles_after is not None and not 0 <= triangles_after < fields:
        raise ValueError("Landmark outside replay")
    trace = pad.read_bytes()
    if fields < 4 or len(trace) % 4 or len(trace) < 4 * fields:
        raise ValueError("Provide a complete little-endian pad recording")
    with game.open("rb") as stream:
        header = stream.read(64)
        if len(header) != 64 or header[:4] != b"\x80\x37\x12\x40" or game.suffix.lower() != ".z64":
            raise ValueError("Use an uncompressed big-endian .z64 cartridge")
        stream.seek(0)
        identity = dict(rom_sha256=hashlib.file_digest(stream, "sha256").hexdigest(),
                        pad_sha256=digest(trace), country=header[62], revision=header[63])
    reference = references(manifest, identity, fields) if manifest else {}
    samples = {}

    def collect(field, rgb):
        if field < fields:
            if len(rgb) != 144 or field in samples:
                raise ValueError("Malformed regional sample")
            samples[field] = rgb

    with tempfile.TemporaryDirectory(prefix="cartello-reference-") as directory:
        root = Path(directory)
        (root / ".cartello-test").touch()
        (root / "pad.bin").write_bytes(trace)
        result = run(PROFILE, game.resolve(), "kosmickrisp", root, fields, True,
                     {"CARTELLO_PROFILE_STRIDE": str(STRIDE), "CARTELLO_PROFILE_REGIONS": "1"},
                     {"upscale": 1, "vsync": False}, uncapped=True, timeout=90 + fields / 20,
                     on_regions=collect)
    if not samples or not result["profile"] or result["fields"] != fields:
        raise ValueError("Incomplete profile replay or unsupported VI format")
    report = dict(fields=fields, sampled=len(samples), **compare(reference, samples))
    if triangles_after is not None:
        report["later_triangles"] = triangle_progress(result["samples"], triangles_after, fields)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("pad", type=Path)
    parser.add_argument("--fields", type=int, required=True)
    parser.add_argument("--reference", type=Path)
    parser.add_argument("--triangles-after", type=int, help="Require new 3D work after this field")
    args = parser.parse_args()
    print(json.dumps(measure(args.game, args.pad, args.fields, args.reference, args.triangles_after), indent=2))
