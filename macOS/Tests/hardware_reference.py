"""Analysis helpers for physical hardware measurements only."""
import hashlib
import json
from pathlib import Path
import re
import statistics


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
