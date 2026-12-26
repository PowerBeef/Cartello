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
from gameplay import audio_events, cadence
import compare_runs
from profile_player import intervals

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'Tools'))
import agents
import qualify_native


class PrivateDiagnostics(unittest.TestCase):
    def test_cutoff_does_not_complete_a_partial_list(self):
        self.assertEqual(qualify_native.worker_cutoff([]), ({}, None))
        self.assertEqual(qualify_native.worker_cutoff(['CUTOFF 1 0']),
                         ({'pending_irq': True, 'partial_list': False}, None))
        for case in (['CUTOFF 1 1'], ['CUTOFF 0 1'], ['CUTOFF 0 0'],
                     ['CUTOFF 1 0'] * 2, ['CUTOFF -1']):
            self.assertIsNotNone(qualify_native.worker_cutoff(case)[1])

    def test_reply_clock_and_missing_poll(self):
        transfers = []
        stats = qualify_native.timing_summary(
            ['T 0 171 5 2314', 'S 1 1 182', 'J 1 1 183'], transfers)
        self.assertEqual(stats['controller']['clocks_since_vi'], 12)
        self.assertEqual(transfers, [(5, 2314)])
        delta = qualify_native.first_difference(
            ([['0']*5, ['1']*5], [['10']], {}),
            ([['1']*5, ['0']*5], [], {30:'ab'}))
        self.assertEqual(delta['poll_fields'], [10, None])
        self.assertEqual(delta['ai_count_mismatches'], 2)
        self.assertEqual(delta['ai_peak_drift_words'], 1)
        self.assertEqual(delta['unpaired_image'], 30)


SAMPLE = """Running saturation...
Test 'saturation' for value 1 failed: bad high lane
n64-systemtest 3.0.0 (base=1 timing=0 cycle=0 cp0-hazards=0)
Finished in 1.00s. Base: Failed 1 of 2 tests (50% success rate)
Slowest tests: saturation (1.00s)
"""


class CadenceTests(unittest.TestCase):
    def test_guest_flips_are_separate_from_field_rate(self):
        row = dict(warmup=2, requested_fields=121)
        values = [5, 4] + [0, 1] * 30 + [1, 2, 0] * 20 + [1, 7]
        trace = 'field,origin_changes\n' + ''.join(f'{i},{n}\n' for i, n in enumerate(values))
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'cadence.csv'
            path.write_text(trace)
            self.assertEqual(cadence(path, row), dict(origin_changes=91, repeated_fields=50,
                                                      multiple_changes=20, per_60_fields=[30, 60]))
            for bad in (trace.replace('changes', 'other'), trace.replace('3,1\n', '3,-1\n'),
                        trace.replace('2,0\n', ''), trace.split('122,1')[0]):
                path.write_text(bad)
                with self.assertRaises(ValueError):
                    cadence(path, row)


def parse(text):
    return accuracy.parse(text, 'base') | dict(revision='test', sha256='same')


class AudioTrace(unittest.TestCase):
    def test_missing_fields_and_short_recovery_are_visible(self):
        trace = ('field,time_us,hz,in_frames,queued_frames,available_bytes,pad_frames,output_period_us\n'
                 '8,1000,32000,1000,0,0,320,23220\n'
                 '9,17700,32000,80,800,500,0,23220\n'
                 '21,218500,32000,230,7,0,1000,23220\n'
                 '22,235200,32000,534,7,0,780,23220\n')
        row = dict(audio_empty=3, audio_queue=dict(submissions=4, initial_empty=1, later_empty=2))
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'queue.csv'
            path.write_text(trace)
            events = audio_events(path, row)
            self.assertEqual([e['fields_without_submission'] for e in events], [None, 11, 0])
            self.assertEqual([e['interval_us'] for e in events], [None, 200800, 16700])
            self.assertEqual(events[0]['padding_us'], 10000)
            for bad in (trace.rsplit('22,', 1)[0], trace.replace('218500', '2'),
                        trace.replace('500,0,23220', '0,0,23220'), trace.replace('pad_frames', 'bytes')):
                path.write_text(bad)
                with self.assertRaises(ValueError):
                    audio_events(path, row)


class Accuracy(unittest.TestCase):
    def test_partial_or_empty(self):
        for text in ('', SAMPLE[:-1], SAMPLE * 2, SAMPLE.split('Slowest')[0],
                     SAMPLE.replace('1 of 2', '0 of 0').replace(' failed:', ' passed:'),
                     SAMPLE.replace('1 of 2', '2 of 2'), SAMPLE.replace('base=1', 'base=0'),
                     SAMPLE + 'Exception storm detected\n', SAMPLE + 'no tests were executed\n'):
            with self.subTest(text=text), self.assertRaises(ValueError):
                parse(text)

    def test_cop1_stress_requires_every_operation_in_order(self):
        names = [f'Running {op} (randomized - stresstest)...\n' for op in
                 'ADD.S ADD.D SUB.S SUB.D MUL.S MUL.D DIV.S DIV.D SQRT.S SQRT.D CVT.S.W CVT.W.S'.split()]
        text = (''.join(names)
                + 'n64-systemtest 3.0.0 (base=0 timing=0 cycle=0 cp0-hazards=0)\n'
                + 'Finished in 1500.00s. Base: Failed 0 of 12 tests (100% success rate)\n'
                + 'Slowest tests: DIV.D (100.00s)\n')
        self.assertEqual(accuracy.parse(text, 'cop1_stress_test')['total'], 12)
        for invalid in [text.replace(names[0], ''), text.replace(names[0], names[1]),
                        text.replace('of 12', 'of 11'), text.replace('base=0', 'base=1')]:
            with self.assertRaises(ValueError):
                accuracy.parse(invalid, 'cop1_stress_test')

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

    def test_isolated_hazards_keep_original_assertions_and_identity(self):
        names = ['Random (read early)', 'MTC0/MFC0 COUNT hazards',
                 'SoftwareInterrupt1 (enabled, hazard)',
                 'SoftwareInterrupt1 (enable but disable right away)',
                 'SoftwareInterrupt12 (enable and disable after one nop)']
        text = ''.join(f'Running {name}...\n' for name in names)
        text += ('n64-systemtest 3.0.0 (base=0 timing=0 cycle=0 cp0-hazards=1)\n'
                 'CP0-hazards: Failed 0 of 5 tests (100% success rate)\nSlowest tests: example\n')
        before = json.loads(Path(__file__).with_name('nemu-isolated-cop0hazard.json').read_text())
        parsed = accuracy.parse(text, accuracy.CP0_ISOLATED)
        after = before | parsed
        self.assertEqual(accuracy.compare(before, after), 0)
        self.assertEqual(parsed['names_digest'], accuracy.parse(text, 'cop0hazard')['names_digest'])
        for bad in (text.replace('0 of 5', '0 of 4'), text.replace(names[0], names[1]),
                    text.replace('base=0', 'base=1')):
            with self.assertRaises(ValueError):
                accuracy.parse(bad, accuracy.CP0_ISOLATED)
        for change in (dict(group='cop0hazard'), dict(patch_sha256='different'), dict(failed=1)):
            with self.assertRaises(ValueError):
                accuracy.compare(before, after | change)

        probe = 'Running Count wrap, simultaneous IP7 and IP0, Compare acknowledgement...\n'
        original = f'Running {names[2]}...\n'
        full = text.replace(original, probe+original).replace('0 of 5', '0 of 6')
        timer = json.loads(Path(__file__).with_name('nemu-timer-cop0hazard.json').read_text())
        result = timer | accuracy.parse(full, accuracy.CP0_TIMER)
        self.assertEqual(accuracy.compare(timer, result), 0)
        for bad in (text, full.replace(probe+original, original+probe), full.replace(names[-1], names[0])):
            with self.assertRaises(ValueError):
                accuracy.parse(bad, accuracy.CP0_TIMER)
        for change in (dict(failed=1), dict(probe_sha256='other')):
            with self.assertRaises(ValueError):
                accuracy.compare(timer, result | change)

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
    def test_cpu_requires_changing_nonblack_output_after_boot(self):
        rows = {s: [[0, '320x240', '1', 1, 'boot'], [30, '320x240', '1', 1, 'a'],
                    [60, '320x240', '1', 1, 'b']] for s in ('vi', 'final')}
        compare_runs.verify_cpu_progress(rows)
        for stage in rows:
            for change in ([60, '320x240', '1', 1, 'a'], [60, '320x240', '1', 0, 'b']):
                frozen = copy.deepcopy(rows)
                frozen[stage][-1] = change
                with self.assertRaises(ValueError):
                    compare_runs.verify_cpu_progress(frozen)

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
