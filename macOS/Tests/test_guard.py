"""The Claude Code guard refuses private paths and leaves ordinary commands alone."""
import importlib.util
from pathlib import Path
import subprocess
import tempfile
import unittest

SOURCE = Path(__file__).resolve().parents[2] / '.claude/hooks/guard.py'
spec = importlib.util.spec_from_file_location('guard', SOURCE)
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)


class GuardTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.git('init', '-q')
        for name in ('Research.local/cases', 'roms', 'src'):
            (self.root / name).mkdir(parents=True)
        (self.root / '.gitignore').write_text('/Research.local/\n/roms/\ntarget/\n')
        (self.root / 'Research.local/reserved.txt').write_text('# private\nResearch.local/cases/held.json\n')
        for name in ('Research.local/notes.md', 'Research.local/cases/held.json', 'roms/game.z64', 'src/a.rs'):
            (self.root / name).write_text('x')

    def git(self, *args):
        subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@example.com', *args], cwd=self.root,
                       check=True, capture_output=True)

    def verdict(self, command, cwd=None, root=None):
        event = dict(tool_name='Bash', tool_input=dict(command=command), cwd=str(cwd or self.root))
        result = guard.decide(event, root or self.root)
        return result and result[0]

    def tool(self, name, path):
        event = dict(tool_name=name, tool_input=dict(file_path=path), cwd=str(self.root))
        result = guard.decide(event, self.root)
        return result and result[0]

    def expect(self, verdict, *commands, **options):
        for command in commands:
            with self.subTest(command=command):
                self.assertEqual(self.verdict(command, **options), verdict)

    def linked(self, name):
        self.git('add', 'src/a.rs')
        self.git('commit', '-q', '-m', 'x')
        self.git('worktree', 'add', '-q', name)
        return self.root / name

    def test_private_paths_cannot_be_staged(self):
        self.expect('deny', 'git add Research.local/notes.md', 'git add -f src/a.rs', 'git add -Af', 'git stage roms',
                    'git add ./Research.local', f'git add "{self.root}/Research.local/notes.md"',
                    'cd src && git add ../Research.local/notes.md', 'git -C src add ../roms/game.z64',
                    'true; git add target/report.json', 'git status\ngit add research.local/notes.md',
                    "echo it's\ngit add roms/game.z64", 'git add src/a.rs \\\n  roms/game.z64')

    def test_loose_private_file_blocks_every_broad_add(self):
        for name in ('src/dump.z64', 'src/slot.state0'):
            (self.root / name).write_text('x')
            self.expect('deny', 'git add .', 'git add -A', 'git add src', 'git add src/*', 'git add :/', 'git add -Av',
                        'cd "$(git rev-parse --show-toplevel)" && git add -A', 'git -C "$PWD" add -A',
                        'git ls-files -zo --exclude-standard | xargs -0 git add', 'cd src && ls; cd .. && git add -A')
            self.expect(None, 'git add src/a.rs', 'git add -u')
            (self.root / name).unlink()

    def test_staged_or_committed_private_file_cannot_be_shared(self):
        self.git('add', '-f', 'roms/game.z64')
        self.expect('deny', 'git commit -m x')
        self.git('commit', '-q', '-m', 'x')
        self.expect('deny', 'git push')

    def test_reserved_cases_stay_closed(self):
        self.expect('deny', 'cat Research.local/cases/held.json', 'cd Research.local/cases && cat held.json',
                    'cat Research.local/cases/*', 'cat Research.local/*/held.json', 'cat Research.local/**',
                    'grep -r x Research.local', 'time grep -r x Research.local', 'rg x Research.local/cases',
                    'grep -rn needle .', 'grep -rn needle', 'diff -r Research.local /tmp/y',
                    'cp -R Research.local /tmp/x', 'find Research.local -type f | xargs grep x',
                    'find Research.local -type f -exec cat {} +', 'bash -c "cat Research.local/cases/held.json"',
                    'echo "$(cat Research.local/cases/held.json)"',
                    'python3 read.py --plan=Research.local/cases/held.json',
                    "python3 - <<'EOF'\nopen('Research.local/cases/held.json')\nEOF")
        for name in ('Read', 'Edit', 'Grep'):
            self.assertEqual(self.tool(name, 'Research.local/cases/held.json'), 'deny')

    def test_worktree_uses_the_main_private_folder(self):
        linked = self.linked('linked')
        event = dict(tool_name='Read', cwd=str(linked),
                     tool_input=dict(file_path=str(self.root / 'Research.local/cases/held.json')))
        self.assertEqual(guard.decide(event, linked)[0], 'deny')
        (linked / 'dump.z64').write_text('x')
        self.expect('deny', 'git add -A', cwd=linked)
        self.expect('deny', 'git add -A', cwd=linked, root=linked)

    def test_game_folder_asks_in_shell_and_is_closed_to_file_tools(self):
        self.expect('ask', 'python3 run.py --roms roms', 'ls roms/game.z64', 'python3 run.py --roms=roms')
        self.assertEqual(self.tool('Read', 'roms/game.z64'), 'deny')

    def test_ordinary_work_is_untouched(self):
        self.expect(None, 'git add src/a.rs .gitignore', 'git add -A', 'git add src/*', 'git push',
                    'git commit -m "Keep roms and target/ private"', 'git diff --cached --check', 'ls *', 'wc -l *',
                    'for f in *; do echo "$f"; done', "find src -name '*.json'", "git ls-files '*.json'",
                    'cat Research.local/notes.md', 'ls target', 'git show HEAD:src/a.rs', 'grep -rn needle src',
                    'grep -n roms .gitignore', 'rg rom src', 'rg roms', 'git log --grep=roms',
                    'grep -rn x --exclude-dir=roms src', 'grep -rn x --exclude-dir=Research.local .',
                    'cp src/a.rs Research.local/', './macOS/build.sh test',
                    "git commit -F - <<'EOF'\nIgnore roms/ and never git add -f\n* item\nEOF",
                    "cat > src/notes.md <<'EOF'\ngit add -f roms/game.z64\nEOF")
        self.assertIsNone(self.tool('Read', 'src/a.rs'))


if __name__ == '__main__':
    unittest.main()
