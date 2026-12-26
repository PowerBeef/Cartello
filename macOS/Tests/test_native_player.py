"""Synthetic input and capture integrity checks without a GPU or a ROM directory."""
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

import native_player as native
from smoke import video_test


class NativeCapture(unittest.TestCase):
    def test_guest_pair_order_and_alpha(self):
        self.assertEqual(native.expand(struct.pack('<I', 0xf80107c1), 2),
                         bytes.fromhex('ff0000ff00ff00ff'))
        self.assertEqual(native.expand(struct.pack('<I', 0x12345600), 4),
                         bytes.fromhex('123456ff'))

    def test_reject_truncation_extra_data_and_changed_coverage(self):
        with tempfile.TemporaryDirectory() as name, patch.object(native, 'PIXELS', 2), patch.object(native, 'FIELDS', 2):
            root = Path(name)
            source = struct.pack('<II', 0x123456e0, 0xabcdef00) * 2
            image = native.expand(source, 4)
            for raw, rgba in [(source[:-1], image), (source, image+b'x'),
                              (b'\x00'+source[1:], image), (source, image[:-1]+b'\x00')]:
                (root/'surface.bin').write_bytes(raw)
                (root/'rgba.bin').write_bytes(rgba)
                with self.assertRaises(ValueError):
                    native.check_surfaces(root, source, 4)
            (root/'surface.bin').write_bytes(source)
            (root/'rgba.bin').write_bytes(image)
            native.check_surfaces(root, source, 4)

    def test_raster_guests_are_distinct_and_require_visible_markers(self):
        raster = native.raster
        images = {bytes(raster.guest(k)) for k in raster.CASES}
        self.assertEqual(len(images), len(raster.CASES))
        with self.assertRaises(ValueError):
            raster.guest('unknown')
        for case in raster.CASES:
            with self.subTest(case=case), self.assertRaises(ValueError):
                raster.check(case, bytes(320*240*4))

    def test_display_and_transfer_coverage(self):
        ext = native.ext
        self.assertEqual(len(ext.FIELDS), native.FIELDS)
        self.assertEqual(set(ext.GRANTS), set(ext.FORMATS) | set(ext.CYCLES))
        self.assertTrue(set(ext.HALF) <= set(ext.DISPLAYS) <= set(native.raster.CASES))
        self.assertEqual(len(native.raster.CASES), len(set(native.raster.CASES)))
        self.assertEqual(bytes(native.raster.guest('pal'))[0x3e], ord('P'))
        self.assertEqual({(status >> 8) & 3 for status in ext.VIDEO.values()}, set(range(4)))

    def test_scheduler_counts(self):
        self.assertNotEqual(native.mixed_test(native.scheduler_program()), native.mixed_test())
        record = 'SCHEDULE 5 2 1 4 9 3 1 6'
        self.assertEqual(native.schedule_stats(record, 7)['dual'], 1)
        for bad in [record+' 0', record+'\n'+record, 'SCHEDULE 5 6 1 4 9 3 1 6',
                    'SCHEDULE 5 2 -1 4 9 3 1 6', 'SCHEDULE 5 2 1 4 9 3 1 7']:
            with self.assertRaises(ValueError):
                native.schedule_stats(bad, 7)
        with self.assertRaises(ValueError):
            native.schedule_stats(record, 6)

    def test_grants_and_dmem_overlap(self):
        schedule = dict(overlap=2, contended=1)
        line = "BANKS 3 1 2\nGRANTS 1 2 3 4 5 6 0 0 0 1 0"
        self.assertEqual(native.grant_stats(line, schedule)['waits']['cartridge'], 1)
        for bad in (line+' 0', line[:-2], line+'\n'+line,
                    line.replace('1 2', '3 2'), line.replace('4 5', '4 0'),
                    line.replace('3 4', '-1 4'), line[:-1]+'1'):
            with self.assertRaises(ValueError):
                native.grant_stats(bad, schedule)

    def test_dma_guest_and_stats(self):
        self.assertNotEqual(native.mixed_test(native.dma_program()), native.mixed_test())
        self.assertEqual(native.bus_stats('BUS 64 31 1 4 7')['before_completion'], 31)
        for line in ['', '0 1 0 0 0', '1 0 -1 0 0', '1 0 0 0', '1 0 0 0 0 0']:
            with self.assertRaises(ValueError):
                native.bus_stats('BUS ' + line)

    def test_chain_counts(self):
        self.assertEqual(native.chain_stats('CHAIN 100 32 8')['hits'], 8)
        self.assertEqual(native.chain_stats('CHAIN 0 0 0')['steps'], 0)
        for line in ['', '0 0 1', '1 0 0', '1 3 0', '10 8 11', '50 33 0', '1 2 0 0']:
            with self.assertRaises(ValueError):
                native.chain_stats('CHAIN ' + line)

    def test_translated_counts(self):
        record = 'LOWERED 2 4 6 1 7'
        self.assertEqual(native.lowered(record)['fp'], 7)
        for bad in ['', record+'\n'+record, record+' 1', 'LOWERED 1 2 3 4',
                    'LOWERED 2 4 7 0 0', 'LOWERED 2 4 0 0 -1']:
            with self.assertRaises(ValueError):
                native.lowered(bad)

    def test_guest_fits_with_timer_probe(self):
        import timer_probe as timer
        self.assertGreaterEqual(native.EXTENSION, timer.OFFSET + 4*len(timer.LABELS))
        native.mixed_test(timer.probe())

    def test_timer_controls(self):
        import timer_probe as timer
        with patch.object(timer, 'FIELDS', 25), patch.object(timer, 'PIXELS', 64):
            data = bytearray(25 * 64 * 2)
            with self.assertRaises(ValueError):
                timer.read(data)
            for value in (0, 0x8000):
                struct.pack_into('<12I', data, 24*128+timer.OFFSET, 0, 0, value, value, 0,
                                 0x8000, 0x8000, 0x8100, 0x8000, 0, 0x8000, 0)
                self.assertEqual(timer.read(data)[2:4], (value, value))
            for index in (3, 5, 6, 7, 8, 10):
                damaged = data.copy()
                struct.pack_into('<I', damaged, 24*128+timer.OFFSET+4*index, 0)
                with self.assertRaises(ValueError):
                    timer.read(damaged)
            with self.assertRaises(ValueError):
                timer.read(data[:-1])

    def test_command_bounds_and_distinct_guests(self):
        for words in ([], [1], [0]*242):
            with self.assertRaises(ValueError):
                video_test(clipped32=True, commands=words)
        self.assertNotEqual(native.triangle_test(), video_test(clipped32=True))
        self.assertNotEqual(native.triangle_test(overlap=True), native.triangle_test())
        self.assertNotEqual(native.controller_test(after_blue=native.exercise()), native.controller_test())

    def test_exact_v1_hidden_plane_and_envelope(self):
        from qualification import FILL
        from save_compatibility import fixture
        for mb in (4, 8):
            size = mb << 20
            plane = 0x40000 + 80 + 4096
            ram = bytearray(size)
            ram[:4] = struct.pack('<I', 0x12345678)
            ram[0x180:0x188] = struct.pack('<II', 0x401a6800, 0x401b7000)
            ram[0x318:0x31c] = ram[0x3f0:0x3f4] = struct.pack('<I', size)
            ram[0x100000:0x100000+len(FILL)] = FILL
            ram[0x140000:0x140004] = bytes((1,0,0,0))
            device = bytes((128,128,128,mb >> 1)) + ram
            expected = bytearray(fixture(mb)[1]['rdp_state'])
            expected[0x40030:0x40038] = struct.pack('<Q', 1)
            expected[plane:plane+2] = b'\0\0'
            expected[plane+0xc0:plane+0xda] = bytes(26)
            expected[plane+0xc3] = 3   # high half of 0x401b7000
            expected[plane+0x200:plane+size//2] = bytes(size//2 - 0x200)
            expected[plane+0x80000:plane+0x80000+len(FILL)//2] = b'\x03'*(len(FILL)//2)
            expected[plane+0xa0000] = 3
            native.check_full_fill_v1(expected, device, mb)
            for index in (0x40030, plane - 1, plane + 2, plane + 0xc3,
                          plane + 0x200, plane + 0xa0000, plane + size//2, -1):
                bad = expected.copy()
                bad[index] ^= 1
                with self.assertRaises(ValueError):
                    native.check_full_fill_v1(bad, device, mb)
            with self.assertRaises(ValueError):
                native.check_full_fill_v1(expected, device[1:], mb)
            with self.assertRaises(ValueError):
                native.check_full_fill_v1(expected[:-1], device, mb)


class MeterValidation(unittest.TestCase):
    def test_measurement_input_is_pinned(self):
        from native_dp import cases

        with tempfile.TemporaryDirectory() as folder:
            log = Path(folder) / "sample_results.txt"
            log.write_bytes(b"Pipe: 1ms, 2ms, 3ms")
            with self.assertRaisesRegex(ValueError, "pinned"):
                cases(log)

    def test_unwritten_counter_records_are_rejected(self):
        from native_dp import Case, readback

        data = bytearray(native.PIXELS * 2 * native.FIELDS)
        report = 32 * native.PIXELS * 2 + 80
        spec = Case(1, False)
        with self.assertRaisesRegex(ValueError, "interrupt"):
            readback(data, spec)
        struct.pack_into("<I", data, report + 40, 32)
        with self.assertRaisesRegex(ValueError, "color"):
            readback(data, spec)
        struct.pack_into("<I", data, report + 24, 0x07C107C1)
        self.assertEqual(readback(data, spec)[6], 0x07C107C1)
        with self.assertRaisesRegex(ValueError, "color"):
            readback(data, Case(1, False, alpha=True))
        with self.assertRaisesRegex(ValueError, "Incomplete"):
            readback(memoryview(data)[:-1], spec)
