"""Fast negative fixtures without a GPU, a test cartridge or third-party modules."""
import copy
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import accuracy
import compare_runs as pairs
from profile_player import intervals

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'Tools'))
import agents

SAMPLE = """Running saturation...
Test 'saturation' for value 1 failed: bad high lane
n64-systemtest 3.0.0 (base=1 timing=0 cycle=0 cp0-hazards=0)
Finished in 1.00s. Base: Failed 1 of 2 tests (50% success rate)
Slowest tests: saturation (1.00s)
"""


def parse(text):
    return accuracy.parse(text, 'base') | dict(revision='test', sha256='same')


class Accuracy(unittest.TestCase):
    def test_fixed_and_iterated_suites(self):
        fixed = 'Driver: mesa\nRunning suite: texture-load-tile-16\n====== PASSED ======\n'
        self.assertTrue(accuracy.passed_suite(fixed, 'texture-load-tile-16', 'mesa'))
        self.assertFalse(accuracy.passed_suite(fixed + fixed, 'texture-load-tile-16', 'mesa'))
        raster = fixed.replace('texture-load-tile-16', 'fill-16')
        self.assertFalse(accuracy.passed_suite(raster, 'fill-16', 'mesa'))
        raster = ''.join(f'Iteration {i} passed\n' for i in range(3)) + raster
        self.assertTrue(accuracy.passed_suite(raster, 'fill-16', 'mesa'))
        self.assertFalse(accuracy.passed_suite(raster, 'fill-16', 'wrong'))

    def test_partial_or_empty(self):
        for text in ('', SAMPLE[:-1], SAMPLE * 2, SAMPLE.split('Slowest')[0],
                     SAMPLE.replace('1 of 2', '0 of 0').replace(' failed:', ' passed:'),
                     SAMPLE.replace('1 of 2', '2 of 2'), SAMPLE.replace('base=1', 'base=0'),
                     SAMPLE + 'Exception storm detected\n', SAMPLE + 'no tests were executed\n'):
            with self.subTest(text=text), self.assertRaises(ValueError):
                parse(text)

    def test_cp0_with_base_requires_both_sections(self):
        def combined(base, irq):
            return ('Running arithmetic...\nRunning software IRQ...\n'
                    + 'n64-systemtest 3.0.0 (base=1 timing=0 cycle=0 cp0-hazards=1)\n'
                    + f'Finished in 1.00s. Base: {base}\n{irq}Slowest tests: arithmetic (1.00s)\n')

        base = 'Failed 0 of 2 tests (100% success rate)'
        irq = 'CP0-hazards: Failed 0 of 1 tests (100% success rate)\n'
        text = combined(base, irq)
        result = accuracy.parse(text, accuracy.CP0_WITH_BASE)
        self.assertEqual((result['total'], result['failed']), (3, 0))
        self.assertEqual(result['sections']['CP0-hazards'], dict(total=1, failed=0))
        # A failure in either section must fail the entire comparison.
        before = result | dict(revision='test', sha256='same')
        for label, failed in [('arithmetic', combined(base.replace('0 of', '1 of'), irq)),
                              ('software IRQ', combined(base, irq.replace('0 of', '1 of')))]:
            failed = f"Test '{label}' failed: bad result\n" + failed
            after = accuracy.parse(failed, accuracy.CP0_WITH_BASE) | dict(revision='test', sha256='same')
            self.assertEqual(accuracy.compare(before, after), 1)
        for broken in (SAMPLE, text.replace('base=1', 'base=0'), combined(base, ''),
                       combined(base, irq * 2), combined(base, irq.replace('0 of 1', '0 of 0')),
                       combined(base, irq.replace('0 of 1', '1 of 1'))):
            with self.subTest(text=broken), self.assertRaises(ValueError):
                accuracy.parse(broken, accuracy.CP0_WITH_BASE)
        with self.assertRaises(ValueError):
            accuracy.parse(text, 'cop0hazard')
        after = copy.deepcopy(before)
        after['sections']['CP0-hazards']['total'] += 1
        after['sections']['Base']['total'] -= 1
        with self.assertRaises(ValueError):
            accuracy.compare(before, after)

    def test_changed_failure_same_total(self):
        before = parse(SAMPLE)
        after = parse(SAMPLE.replace('value 1', 'value 2'))
        self.assertEqual(accuracy.compare(before, after), 1)
        self.assertEqual(accuracy.compare(before, before), 0)
        with self.assertRaises(ValueError):
            accuracy.compare(before, after | dict(sha256='different'))
        compact = dict(before, failure_digest=hashlib.sha256(
            json.dumps(before['failures'], sort_keys=True).encode()).hexdigest())
        self.assertEqual(accuracy.compare(compact, before), 0)
        with self.assertRaises(ValueError):
            accuracy.compare(compact, after)

    def test_timeout_is_fatal_even_with_text(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(accuracy, 'LAB', Path(temp)):
            (Path(temp) / 'base.z64').write_bytes(b'fixture')
            metadata = dict(group='base', revision='4e5d72c7503639f60bd2d6268d6b09d7ee2f045b',
                            sha256=hashlib.sha256(b'fixture').hexdigest())
            (Path(temp) / 'base.json').write_text(json.dumps(metadata))

            def timeout(app, game, driver, root, **options):
                (root / 'isviewer.txt').write_text(SAMPLE)
                raise TimeoutError('test timeout')

            with patch.object(accuracy, 'run', timeout), self.assertRaisesRegex(RuntimeError, 'test timeout'):
                accuracy.guest('base', Path('unused'), 1)


class Comparison(unittest.TestCase):
    def test_injected_image_error(self):
        a = {s: [[0, '320x240', '1', 1, 'abcd'], [30, '320x240', '1', 1, 'ef01']]
             for s in ('vi', 'final')}
        b = copy.deepcopy(a)
        self.assertIsNone(pairs.first_divergence(a, b))
        b['final'][1][-1] = 'ef00'
        self.assertEqual(pairs.first_divergence(a, b), dict(stage='final', field=30))
        b['vi'].pop(0)
        self.assertEqual(pairs.first_divergence(a, b), dict(stage='vi', field=0))

    def rows(self):
        work = dict(driver='kosmickrisp', fields=300, fast=True, image_id='abc')
        return [dict(side=s, pair=i // 2, workload=work, fields=300, scanouts=300, diagnostic=False,
                     verified=True, vi_per_s=104 if s == 'B' else 100, peak_mib=300,
                     cpu_us_per_field=100, p99_ms=10, over_25ms=0, over_50ms=0, audio_empty=0)
                for i, s in enumerate('ABBAABBAAB')]

    def test_reject_mixed_or_invalid_data(self):
        for change in (dict(diagnostic=True), dict(side='B'), dict(pair=1), dict(verified=False),
                       dict(workload={}), dict(fields=0), dict(peak_mib=float('nan')),
                       dict(images={'vi': [1]}), dict(error='timeout'), dict(scanouts=128)):
            data = self.rows()
            data[0].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                pairs.summarize_pairs(data)
        with self.assertRaises(ValueError):
            pairs.summarize_pairs(self.rows()[:-1])

    def test_decision(self):
        data = self.rows()
        self.assertEqual(pairs.summarize_pairs(data[:4])['decision'], 'inconclusive')
        self.assertEqual(pairs.summarize_pairs(data)['decision'], 'candidate')
        data[1]['audio_empty'] = 1
        self.assertEqual(pairs.summarize_pairs(data)['decision'], 'investigate')

    def test_timer_validation(self):
        sample = 'CARTELLO_TIMER_V1 60 300 vi-scale 10 8 0.8\n'
        self.assertEqual(intervals(sample)['vi-scale']['us_per_context'], 8)
        for text in ('', sample * 2, sample.replace('10 ', 'nan '), sample.replace('300', '60')):
            with self.assertRaises(ValueError):
                intervals(text)


class Tools(unittest.TestCase):
    def test_run_id_and_links(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(agents, 'LAB', Path(temp).resolve()):
            folder = agents.LAB / 'results/pair-12345678'
            folder.mkdir(parents=True)
            for value in ('../pair-12345678', '/tmp/data', 'pair-12345678/x', ''):
                with self.assertRaises(ValueError):
                    agents.first_divergence(value)
            target = agents.LAB / 'example'
            target.write_text('{"divergence":null}')
            (folder / 'check.json').symlink_to(target)
            with self.assertRaises(ValueError):
                agents.first_divergence(folder.name)
            self.assertEqual(agents.list_runs(), [])


if __name__ == '__main__':
    unittest.main()
