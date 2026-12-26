"""check.py selects lanes and names the checks it does not run."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'Tools'))
import check


class CheckTests(unittest.TestCase):
    def lanes(self, *paths, tier='auto'):
        return set(check.choose(tier, paths)[0])

    def remaining(self, *paths, tier='auto'):
        return ' '.join(check.choose(tier, paths)[1])

    def test_lanes_follow_the_changed_files(self):
        self.assertEqual(self.lanes('README.md'), set(check.FAST))
        for path in ('src/device.rs', 'data/cheats.json', 'parallel-rdp/a.cpp', 'Cargo.lock'):
            self.assertLessEqual({'rust', 'clippy', 'vectors'}, self.lanes(path), path)
        for path in ('macOS/App/Library.swift', 'macOS/Tests/MacTests.swift'):
            self.assertLessEqual({'rust', 'swift-types'}, self.lanes(path), path)

    def test_a_core_and_app_change_keeps_the_dependency_check(self):
        lanes = check.choose('auto', ['src/device.rs', 'macOS/App/Library.swift'])[0]
        self.assertEqual(lanes['rust'], check.CORE['rust'])
        self.assertIn('swift-types', lanes)

    def test_checks_left_to_run_are_named_for_every_tier(self):
        for tier in ('auto', 'core'):
            text = self.remaining('src/device.rs', 'Cargo.lock', tier=tier)
            for name in ('save_compatibility.py', 'speed result', 'release.py audit'):
                self.assertIn(name, text)
        self.assertIn('cheats.py', self.remaining('macOS/Tests/cheats.py'))
        self.assertIn('updates.py', self.remaining('macOS/App/SoftwareUpdates.swift'))
        self.assertEqual(self.remaining('README.md'), '')

    def test_every_named_script_exists(self):
        for name in check.FOLLOW_UP:
            if name.startswith('macOS/'):
                self.assertTrue((check.ROOT / name).is_file(), name)

    def repository(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.git(root, 'init', '-q', '-b', 'main')
        (root / 'src').mkdir()
        (root / 'src/old.rs').write_text('fn main() {}\n' * 20)
        self.commit(root)
        self.git(root, 'checkout', '-q', '-b', 'work')
        return root

    @staticmethod
    def git(root, *args):
        subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@example.com', *args], cwd=root, check=True,
                       capture_output=True)

    def commit(self, root):
        self.git(root, 'add', '.')
        self.git(root, 'commit', '-q', '-m', 'x')

    def test_a_moved_file_counts_at_both_paths(self):
        root = self.repository()
        self.git(root, 'mv', 'src/old.rs', 'notes.rs')
        with mock.patch.object(check, 'ROOT', root):
            self.assertEqual(check.changed(), ['notes.rs', 'src/old.rs'])

    def test_commits_on_main_count_until_they_are_pushed(self):
        root = self.repository()
        self.git(root, 'checkout', '-q', 'main')
        self.git(root, 'update-ref', 'refs/remotes/origin/main', 'main')
        (root / 'src/new.rs').write_text('trailing \n')
        self.commit(root)
        with mock.patch.object(check, 'ROOT', root):
            self.assertEqual(check.changed(), ['src/new.rs'])
            self.assertNotEqual(subprocess.run(['sh', '-c', check.WHITESPACE], cwd=root, capture_output=True).returncode, 0)
            self.git(root, 'update-ref', 'refs/remotes/origin/main', 'main')
            self.assertEqual(check.changed(), [])

    def test_whitespace_covers_untracked_and_committed_files(self):
        root = self.repository()
        code = lambda: subprocess.run(['sh', '-c', check.WHITESPACE], cwd=root, capture_output=True).returncode
        self.assertEqual(code(), 0)
        (root / 'new.txt').write_text('trailing \n')
        self.assertNotEqual(code(), 0)
        status = subprocess.check_output(['git', 'status', '--short'], cwd=root, text=True)
        self.assertEqual(status, '?? new.txt\n')
        self.commit(root)
        self.assertNotEqual(code(), 0)


if __name__ == '__main__':
    unittest.main()
