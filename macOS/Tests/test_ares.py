"""Only generated inputs. Tests never invoke a reference binary or touch user data."""
import copy
import unittest

from compare import RUNS, active_start, assess, parse
from compare_runs import METRICS, summarize_current
from save_compatibility import fixture


class ReferenceProtocol(unittest.TestCase):
    def setUp(self):
        self.rom = bytes(61 * 4)
        self.lines = [f'V {i} 1048576 320 2 0 0 0000000000000000' for i in range(61)]
        self.lines.insert(8, 'P 8 1 00000000')
        self.lines.extend(['R 30 ' + '11' * 144, 'R 60 ' + '22' * 144, 'OK 61 1 NTSC 8 60'])

    def decode(self, lines, source='ares'):
        return parse(lines, self.rom, 'NTSC', 8, source=source)

    def test_identity_and_completeness(self):
        self.assertEqual(len(self.decode(self.lines)), 61)
        for other in ['gopher64', 'old-cartello', 'moltenvk', 'unknown']:
            with self.assertRaises(ValueError):
                self.decode(self.lines, other)
        for index in (0, 8, 30, -2, -1):
            lines = self.lines.copy()
            lines.pop(index)
            with self.assertRaises(ValueError):
                self.decode(lines)
        for index, problem in [(8, 'P 8 1 00000001'), (8, 'P 8 3 00000000'), (12, 'V 15 0 0 0 0'),
                               (-1, 'OK 61 1 PAL 8 60'), (-1, 'OK 61 1 NTSC 8 0'), (-1, 'OK 61 1 NTSC 4 60')]:
            lines = self.lines.copy()
            lines[index] = problem
            with self.assertRaises(ValueError):
                self.decode(lines)

    def test_private_blank_is_an_event_and_never_an_image(self):
        lines = self.lines.copy()
        lines[-3] = 'B 30'
        with self.assertRaises(ValueError):
            self.decode(lines)
        def private(events):
            return parse(events, self.rom, 'NTSC', 8, source='ares', private_scanout=True)
        blank = private(lines)
        self.assertTrue(blank[30]['blank'])
        self.assertNotIn('rgb', blank[30])
        runs = {'ares': [blank] * RUNS, 'candidate': [self.decode(self.lines)] * RUNS}
        self.assertEqual(assess(runs, interactive=True)['divergence']['stage'], 'blank')
        for bad in [[], ['B 29'], ['B 30', 'B 30'], ['B 30', self.lines[-3]]]:
            with self.assertRaises(ValueError):
                private(lines[:-3] + bad + lines[-2:])
        lines[-2] = 'B 60'
        with self.assertRaises(ValueError):
            private(lines)

    def test_repeatability_and_first_difference(self):
        seq = self.decode(self.lines)
        runs = {k: [copy.deepcopy(seq) for _ in range(RUNS)] for k in ['ares', 'candidate']}
        self.assertEqual(assess(runs, interactive=True)['status'], 'pass')
        runs['candidate'][0][4]['polls'] += 1
        self.assertEqual(assess(runs, interactive=True)['status'], 'blocked')
        for sample in runs['candidate']:
            sample[4]['polls'] = 0
            sample[6]['ai'] = (2, 'a'*16)
        self.assertEqual(assess(runs, interactive=True)['divergence']['stage'], 'ai')
        for sample in runs['candidate']:
            sample[4]['polls'] = 1
        self.assertEqual(assess(runs, interactive=True)['divergence']['field'], 4)
        with self.assertRaises(ValueError):
            assess(runs | {'prior': [seq]*3}, interactive=True)

    def test_blank_boot_cannot_hide_a_poll(self):
        self.assertEqual(active_start(['V 0 0 0 0 0 0 0000000000000000', 'V 1 0 320 2 0 0 0000000000000000']), 1)
        for lines in [[], ['V 0 0 0 0 0 0 0000000000000000'], ['P 0 1 00000000', 'V 0 0 320 2 0 0 0000000000000000']]:
            with self.assertRaises(ValueError):
                active_start(lines)

    def test_exclude_old_performance_rows(self):
        plan = dict(schema=2, kind='candidate-only', candidate='build', fields=180,
                    fast=False, repetitions=1, workload='cpu')
        row = dict(run=0, candidate='build', fields=180, scanouts=180, worst_ms=19,
                   readback=False, **dict.fromkeys(METRICS, 1))
        self.assertEqual(summarize_current([row], plan)['repetitions'], 1)
        for delta in [dict(candidate='previous'), dict(side='A'), dict(readback=True),
                      dict(scanouts=179), dict(cpu_us_per_field=float('nan'))]:
            with self.assertRaises(ValueError):
                summarize_current([row | delta], plan)

    def test_immutable_format_cases(self):
        for mb in (4, 8):
            _, data = fixture(mb)
            self.assertEqual(len(data['device']), mb*1024*1024+102300)

    def test_retired_interfaces_rejected_by_parsers(self):
        import subprocess
        import sys
        from pathlib import Path
        for module, args in [('save_compatibility', ['--previous', 'unused']),
                             ('save_compatibility', ['--current', 'unused']),
                             ('compare_runs', ['--reference', 'unused']),
                             ('compare', ['synthetic', '--reference', 'unused']),
                             ('gameplay', ['--checkpoint', '2', '--output', 'unused']),
                             ('graphics', ['--driver', 'moltenvk']),
                             ('accuracy', ['base', '--app', 'unused'])]:
            r = subprocess.run([sys.executable, '-B', Path(__file__).with_name(module + '.py'), *args],
                               capture_output=True, timeout=10)
            self.assertEqual(r.returncode, 2, module)
            self.assertIn(b'unrecognized arguments', r.stderr)

    def test_malformed_audio_and_unexpected_samples(self):
        for line in ['V 0 0 320 2 0 -2 0000000000000000',
                     'V 0 0 320 2 0 0 0000000000000001',
                     'V 0 0 320 2 0 5 blank']:
            with self.assertRaises(ValueError):
                self.decode([line] + self.lines[1:])
        with self.assertRaises(ValueError):
            self.decode(self.lines[:-1] + ['R 7 ' + '33'*144] + self.lines[-1:])

    def test_stale_or_mixed_ares_build_fails_closed(self):
        import ares_reference as ref
        import tempfile
        from pathlib import Path
        from unittest.mock import patch
        import json
        with tempfile.TemporaryDirectory() as folder, patch.object(ref, 'LAB', Path(folder).resolve()):
            root = ref.LAB / 'local-12345678'
            for path in (ref.EXE, ref.LIB):
                (root / path).parent.mkdir(parents=True)
                (root / path).write_bytes(b'probe')
            digest = ref.sha(b'probe')
            data = dict(revision=ref.REV, adapter=ref.stamp(), binary=digest,
                        renderer=digest, build=root.name)
            receipt = ref.LAB / 'receipt.json'
            with patch.object(ref, 'LIB_HASH', digest):
                receipt.write_text(json.dumps(data))
                self.assertEqual(ref.reference()[0], root / ref.EXE)
                for key in data:
                    receipt.write_text(json.dumps(data | {key: 'invalid'}))
                    with self.assertRaises(ValueError):
                        ref.reference()
                receipt.write_text(json.dumps(data))
                (root / ref.LIB).write_bytes(b'changed')
                with self.assertRaises(ValueError):
                    ref.reference()

    def test_screen_probe_requires_both_stages_and_scheduled_samples(self):
        import json
        from unittest.mock import Mock
        from compare import check_images
        records = [[i, '320x240', '37', 1, '1'*16] for i in [30, 60, 90]]
        row = dict(case=1, run=1, driver='kosmickrisp', fields=100, requested_fields=100, warmup=0)
        for images in [records[:2], records[1:], records + records[:1], [], [r[:3]+[0, r[4]] for r in records]]:
            path = Mock()
            path.read_text.return_value = json.dumps(row | dict(images=dict(vi=images, final=records)))
            with self.assertRaises(ValueError):
                check_images(path)
