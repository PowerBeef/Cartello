import json
from pathlib import Path
import subprocess
import tempfile
import unittest

from hardware_reference import compare, digest, references, regions, triangle_progress


class ReferenceTests(unittest.TestCase):
    def test_rgb_mean_and_cell_edges(self):
        rgb = bytes(i % 256 for i in range(17 * 13 * 3))
        cells = regions(b"P6\n17 13\n255\n" + rgb)
        self.assertEqual(len(cells), 144)
        self.assertEqual(cells[:3], bytes((27, 28, 29)))
        self.assertEqual(cells[-3:], bytes(sum(rgb[3*(y*17+x)+c]
                                                for y in range(10, 13) for x in range(14, 17)) // 9
                                          for c in range(3)))
        with self.assertRaises(ValueError):
            regions(b"P6\n17 13\n255\n" + rgb[:-1])

    def test_busy_video_loop_does_not_count_as_3d_progress(self):
        samples = [dict(field=f, triangles=n) for f, n in [(0, 0), (60, 20), (120, 20)]]
        self.assertEqual(triangle_progress(samples, 0, 180), 20)
        with self.assertRaises(ValueError):
            triangle_progress(samples, 60, 180)
        with self.assertRaises(ValueError):
            triangle_progress(samples, 120, 180)

    def test_no_implicit_hardware_claim(self):
        self.assertEqual(compare({}, {})["status"], "unverified")
        with self.assertRaises(ValueError):
            compare({30: bytes(144)}, {60: bytes(144)})
        result = compare({30: bytes(144)}, {30: bytes([10]) * 144})
        self.assertEqual(result["regional_rgb_errors"][0]["mean_abs"], 10)

    def test_provenance_and_alignment(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "reference.json"
            data = b"P6\n8 6\n255\n" + bytes(range(144))
            (path.parent / "frame.ppm").write_bytes(data)
            frame = dict(field=30, file="frame.ppm", sha256=digest(data))
            identity = dict(rom_sha256="fixture", pad_sha256="input", revision=2, country=69)
            meta = dict(source="n64-console", console="fixture", alignment="manual",
                        capture_chain="synthetic test", frames=[frame], **identity)
            path.write_text(json.dumps(meta))
            self.assertEqual(references(path, identity, 60)[30], bytes(range(144)))
            for change in (dict(revision=1), dict(country=80), dict(source="emulator"),
                           dict(pad_sha256="wrong"), dict(console=""), dict(frames=[frame, frame]),
                           dict(frames=[dict(frame, field=31)]), dict(frames=[dict(frame, sha256="x")]),
                           dict(frames=[dict(frame, file="../frame.ppm")])):
                path.write_text(json.dumps(meta | change))
                with self.assertRaises(ValueError):
                    references(path, identity, 60)


class TrackerTests(unittest.TestCase):
    def test_direct_and_readback_boundaries(self):
        folder = Path(__file__).resolve().parents[2] / "parallel-rdp"
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / "tracker"
            subprocess.run(["c++", "-std=c++20", "-I", str(folder), "-x", "c++", "-", "-o", str(binary)],
                           check=True, text=True, input="""
#include "rdram_tracker.hpp"
#include <cassert>
int main() {
  RdramTracker tracker;
  using Access = RdramTracker::Access;
  tracker.reset(128);
  tracker.mark(31, 2, Access::Write, 5);
  assert(tracker.conflict(0, 1, false) == 5);
  assert(tracker.conflict(63, 1, true) == 5);
  assert(tracker.conflict(64, 1, true) == 0);
  tracker.mark(72, 1, Access::Read, 7);
  assert(tracker.conflict(71, 1, true) == 0);
  assert(tracker.conflict(72, 1, false) == 0);
  assert(tracker.conflict(79, 1, true) == 7);
  tracker.mark(127, 8, Access::Write, 8);
  assert(tracker.conflict(96, 1, false) == 8);
  assert(tracker.conflict(128, 1, false) == 0);
  assert(tracker.conflict(0, 128, true) == 8);
  tracker.reset(128, 64);
  tracker.mark(63, 2, Access::Write, 9);
  tracker.retire_readback_writes(0, 9);
  assert(tracker.conflict(63, 1, false) == 0);
  assert(tracker.conflict(64, 1, false) == 9);
}
""")
            subprocess.run([binary], check=True)
