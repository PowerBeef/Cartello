"""Paired measurements need complete, ordered pairs that agree before they name a winner."""
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

from compare_builds import METRICS, WORKLOADS, summarize_pairs

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'Tools'))
import agents


class CompareBuildsTests(unittest.TestCase):
    def rows(self, reference, candidate, metric='vi_per_s'):
        values = dict(A=iter(reference), B=iter(candidate))
        return [dict.fromkeys(METRICS, 1.0) | dict(pair=i // 2, side='ABBA'[i % 4], workload='cpu', fields=180,
                                                 scanouts=180) | {metric: next(values['ABBA'[i % 4]])}
                for i in range(2 * len(reference))]

    def plan(self, pairs=5, **extra):
        return dict(schema=1, kind='paired', workload='cpu', fast=True, fields=180, pairs=pairs, minimum_pct=3.0,
                    same_images=True) | extra

    def verdict(self, candidate, **extra):
        rows = self.rows([100.0] * len(candidate), candidate)
        return summarize_pairs(rows, self.plan(len(candidate), **extra))['verdict']

    def test_a_verdict_needs_agreement_size_and_five_pairs(self):
        self.assertEqual(self.verdict([80, 81, 79, 82, 80]), 'slower')
        self.assertEqual(self.verdict([120, 121, 119, 122, 120]), 'faster')
        self.assertEqual(self.verdict([80, 81, 79, 82, 101]), 'no clear difference')
        self.assertEqual(self.verdict([98, 98, 98, 98, 98]), 'no clear difference')
        self.assertEqual(self.verdict([80, 80]), 'no clear difference')

    def test_paced_runs_compare_host_cpu_time(self):
        rows = self.rows([100.0] * 5, [200.0] * 5, 'cpu_us_per_field')
        report = summarize_pairs(rows, self.plan(fast=False))
        self.assertEqual((report['verdict'], report['candidate_speed_pct']['median']), ('slower', -50.0))

    def test_new_stalls_are_reported(self):
        rows = self.rows([100.0] * 5, [100.0] * 5)
        for row in rows:
            row['over_50ms'] = int(row['side'] == 'B')
        self.assertEqual(summarize_pairs(rows, self.plan())['warnings'], ['over_50ms'])

    def test_a_steady_cpu_cost_is_reported_beside_equal_throughput(self):
        rows = self.rows([100.0] * 5, [106.0] * 5, 'cpu_us_per_field')
        report = summarize_pairs(rows, self.plan())
        self.assertEqual((report['verdict'], report['warnings']), ('no clear difference', ['cpu_us_per_field']))
        rows[1]['cpu_us_per_field'] = 99.0
        self.assertEqual(summarize_pairs(rows, self.plan())['warnings'], [])

    def test_overlapping_runs_are_noise_even_when_pairs_agree(self):
        reference = [1532.0, 1742.0, 2003.0, 744.0, 484.0]
        rows = self.rows(reference, [1.1 * value for value in reference], 'cpu_us_per_field')
        report = summarize_pairs(rows, self.plan(fast=False))
        self.assertEqual((report['verdict'], report['warnings']), ('no clear difference', ['noisy']))

    def test_the_run_reader_rechecks_a_comparison(self):
        rows, plan = self.rows([100.0] * 5, [80.0] * 5), self.plan()
        with tempfile.TemporaryDirectory() as temp, patch.object(agents, 'LAB', Path(temp).resolve()):
            folder = agents.LAB / 'results/pair-12345678'
            folder.mkdir(parents=True)
            (folder / 'manifest.json').write_text(json.dumps(plan))
            (folder / 'rows.jsonl').write_text('\n'.join(map(json.dumps, rows)))
            (folder / 'summary.json').write_text(json.dumps(summarize_pairs(rows, plan)))
            self.assertEqual(agents.list_runs(), [folder.name])
            self.assertEqual(agents.compare_runs(folder.name)['verdict'], 'slower')
            (folder / 'summary.json').write_text(json.dumps(summarize_pairs(rows, plan) | dict(verdict='faster')))
            with self.assertRaises(ValueError):
                agents.compare_runs(folder.name)

    def test_incomplete_or_mixed_rows_are_rejected(self):
        good = self.rows([100.0] * 5, [100.0] * 5)
        for rows in (good[:-1], good[::-1], [good[0] | dict(scanouts=179), *good[1:]],
                     [good[0] | dict(workload='idle'), *good[1:]], [good[0] | dict(p99_ms=float('nan')), *good[1:]],
                     [good[0] | dict(vi_per_s=0), *good[1:]]):
            with self.assertRaises(ValueError):
                summarize_pairs(rows, self.plan())

    def test_generated_programs_fit_and_differ(self):
        images = {bytes(build()) for build in WORKLOADS.values()}
        self.assertEqual(len(images), len(WORKLOADS))


if __name__ == '__main__':
    unittest.main()
