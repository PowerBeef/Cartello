"""Claude Code PreToolUse guard for private Cartello data.

Refuses to stage, commit or push private paths, refuses access to reserved validation cases, and asks before a
shell command touches the local game folder. It catches mistakes in ordinary commands. A script can still get
around it, so review staged paths as well.

Reserved cases are listed one per line in the ignored file Research.local/reserved.txt, relative to the checkout.
"""
import fnmatch
import json
import os
from pathlib import Path, PurePosixPath
import re
import shlex
import subprocess
import sys

PRIVATE_FOLDERS = {'research.local', 'roms', 'rom', 'target'}
PRIVATE_NAME = re.compile(r'\.env.*|.*\.(z64|n64|v64|ndd|eep|sra|fla|mpk|dex|state\d*|gputrace|trace'
                          r'|p8|p12|pem|mobileprovision)')
OPERATORS = set(';&|()<>\n')
HEREDOC = re.compile(r'''<<-?[ \t]*(['"]?)(\w+)\1([^\n]*)\n(.*?)^[ \t]*\2[ \t]*$''', re.S | re.M)
GIT_VALUE_OPTIONS = {'-C', '-c', '--git-dir', '--work-tree', '--namespace'}
WRAPPERS = {'time', 'command', 'env', 'nice', 'nohup', 'sudo', 'exec', 'xargs', 'then', 'do', 'else', '!'}
# Their values are patterns, not paths.
PATTERN_OPTIONS = {'--grep', '--author', '--include', '--exclude', '--exclude-dir', '--glob', '--iglob', '--regexp'}
SEARCHES, COPIES = {'grep', 'egrep', 'fgrep', 'rg', 'ag'}, {'cp', 'rsync', 'ditto'}
RECURSIVE = re.compile(r'--recursive|-[a-zA-Z]*[rR][a-zA-Z]*')
RESERVED = 'Refused: reserved validation cases stay unopened until the user releases them.'
GAMES = 'This command touches the private game folder. Continue only if the user asked for it.'


def main_checkout(root):
    """A linked worktree has no private folder. Find the checkout that owns it."""
    pointer = root / '.git'
    if pointer.is_file():
        folder = Path(pointer.read_text().partition(':')[2].strip())
        if folder.parent.name == 'worktrees':
            return folder.parent.parent.parent
    return root


def private(name):
    parts = [part.lower() for part in PurePosixPath(name).parts]
    return bool(parts) and (parts[0] in PRIVATE_FOLDERS or any(PRIVATE_NAME.fullmatch(part) for part in parts))


def matches(path, pattern):
    """Match a shell glob. A single star stays within one folder."""
    if '**' in str(pattern):
        return fnmatch.fnmatchcase(str(path), str(pattern))
    return len(path.parts) == len(pattern.parts) and all(map(fnmatch.fnmatchcase, path.parts, pattern.parts))


def literal(word):
    return not re.search(r'[$`*?\[]|^:', word)


def split(command):
    """Split a shell command into simple commands. Fall back to rough words when quoting is unusual."""
    def scan(text):
        lexer = shlex.shlex(text, posix=True, punctuation_chars=';&|()<>\n')
        lexer.whitespace, lexer.whitespace_split, lexer.commenters = ' \t\r', True, ''
        return list(lexer)
    command = command.replace('\\\n', ' ')
    try:
        tokens = scan(command)
    except ValueError:
        tokens = []
        for line in command.splitlines():
            try:
                tokens += [*scan(line), '\n']
            except ValueError:
                tokens += [*re.split(r'''[\s;&|()<>'"]+''', line), '\n']
    groups = [[]]
    for token in tokens:
        if token and set(token) <= OPERATORS:
            groups.append([])
        elif token:
            groups[-1].append(token)
    return [group for group in groups if group]


class Guard:
    def __init__(self, root, cwd):
        self.root = root
        self.home = main_checkout(root)
        self.here = Path(cwd)
        self.bases = [self.here, root]
        listing = self.home / 'Research.local/reserved.txt'
        lines = listing.read_text().splitlines() if listing.is_file() else []
        self.reserved = [self.home / line.strip() for line in lines if line.strip() and not line.startswith('#')]

    def resolve(self, word):
        word = os.path.expanduser(word)
        return {Path(os.path.normpath(base / word)) for base in self.bases}

    def touches_reserved(self, word):
        return any(path == case or case in path.parents or (not literal(word) and matches(case, path))
                   for path in self.resolve(word) for case in self.reserved)

    def contains_reserved(self, word, whole_checkout=False):
        """True for a private folder that holds a case, or for any folder above it when asked."""
        return any(path in case.parents and (whole_checkout or self.home in path.parents)
                   for path in self.resolve(word) for case in self.reserved)

    def touches_games(self, word):
        folders = [folder for folder in (self.home / 'roms', self.home / 'rom') if folder.exists()]
        return any(path == folder or folder in path.parents for path in self.resolve(word) for folder in folders)

    @staticmethod
    def git(folder, *args):
        result = subprocess.run(['git', *args], cwd=folder, text=True, capture_output=True, timeout=10)
        return [name.strip() for name in result.stdout.split('\0') if name.strip()]

    def staging(self, group):
        """Return a refusal for a git command that would stage or share a private path."""
        names = [PurePosixPath(word).name for word in group]
        if 'git' not in names:
            return None
        start = names.index('git')
        rest, folder = group[start + 1:], self.here
        while rest and rest[0].startswith('-'):
            option = rest.pop(0)
            if option in GIT_VALUE_OPTIONS and rest:
                value = rest.pop(0)
                if option == '-C' and literal(value) and (folder / value).is_dir():
                    folder = Path(os.path.normpath(folder / value))
        if not rest:
            return None
        action, args = rest[0], rest[1:]
        if action in ('add', 'stage', 'update-index'):
            return self.adding(folder, args, 'xargs' in names[:start])
        if action in ('commit', 'push'):
            found = self.git(folder, 'diff', '--cached', '--name-only', '--diff-filter=d', '-z')
            if action == 'push':
                found += self.git(folder, 'log', '--format=', '--name-only', '--diff-filter=d', '-z',
                                  '--branches', '--tags', '--not', '--remotes')
            for name in filter(private, found):
                return f'{name} is private and already staged or committed'
        return None

    def adding(self, folder, args, piped):
        if any(a == '--force' or re.fullmatch(r'-[a-zA-Z]*f[a-zA-Z]*', a) for a in args):
            return 'forced staging bypasses .gitignore'
        top = next((Path(name) for name in self.git(folder, 'rev-parse', '--show-toplevel')), self.root)
        targets = [a for a in args if not a.startswith('-')]
        scopes = [Path(os.path.normpath(folder / os.path.expanduser(target))) for target in targets]
        for target, path in zip(targets, scopes):
            for root in {top, self.root, self.home}:
                if root in path.parents and private(path.relative_to(root).as_posix()):
                    return f'{target} is private'
        # A private file outside .gitignore is rare. While one exists, accept only literal paths that avoid it.
        exact = targets and not piped and all(map(literal, targets))
        listed = exact or piped or targets or any(re.fullmatch(r'--all|-[a-zA-Z]*A[a-zA-Z]*', a) for a in args)
        for name in filter(private, self.git(top, 'ls-files', '-z', '--others', '--exclude-standard')):
            path = top / name
            if listed and (not exact or any(scope == path or scope in path.parents for scope in scopes)):
                return f'{name} looks private and is not ignored'
        return None

    def reading(self, group):
        """Return a verdict for the paths that one simple command names."""
        words = list(group)
        while len(words) > 1 and (words[0] in WRAPPERS or re.match(r'\w+=', words[0])):
            words.pop(0)
        tool, args, paths, ask = PurePosixPath(words[0]).name, words[1:], [], None
        for word in args:
            option, equals, value = word.partition('=')
            if option not in PATTERN_OPTIONS:
                paths += [word, value] if equals and value else [word]
        plain = [path for path in paths if not path.startswith('-')]
        if tool in SEARCHES and plain and not {'-e', '-f'} & set(args):
            pattern = plain.pop(0)
            paths.remove(pattern)
        if tool in COPIES:
            plain = plain[:-1]
        recursive = any(RECURSIVE.fullmatch(a) for a in args)
        skipped = any('Research.local' in a for a in args if a.startswith('--exclude'))
        # ripgrep honors .gitignore from the checkout, so only plain recursive tools are stopped there.
        whole = recursive and tool in ('grep', 'egrep', 'fgrep', 'diff')
        if tool in SEARCHES | COPIES | {'tar', 'zip', 'diff'} and not skipped:
            if any(self.contains_reserved(path, whole) for path in plain or (['.'] if whole else [])):
                return 'deny', RESERVED + ' Search a narrower folder, or use git grep.'
        for path in [words[0], *paths]:
            if self.touches_reserved(path):
                return 'deny', RESERVED
            if self.touches_games(path):
                ask = 'ask', GAMES
        return ask

    def shell(self, command):
        # Heredoc text is data. Only an exact mention of a reserved case matters there.
        texts = [match[4] for match in HEREDOC.finditer(command)]
        if any(case.relative_to(self.home).as_posix() in text for text in texts for case in self.reserved):
            return 'deny', RESERVED
        groups = split(HEREDOC.sub(r'\3', command))
        lists_private = any(group[0] == 'find' and any(map(self.contains_reserved, group[1:])) for group in groups)
        if lists_private and any({'xargs', '-exec', '-execdir'} & set(group) for group in groups):
            return 'deny', RESERVED
        ask = None
        for group in groups:
            if group[0] in ('cd', 'pushd') and len(group) > 1 and literal(group[1]):
                self.here = Path(os.path.normpath(self.here / os.path.expanduser(group[1])))
                self.bases.insert(0, self.here)
            refusal = self.staging(group)
            if refusal:
                return 'deny', f'Refused: {refusal}. Private data never enters Git.'
            verdict = self.reading(group)
            # Look inside bash -c "..." and "$(...)" as well.
            nested = [text for word in group for text in re.findall(r'\$\(([^()]*)\)', word)]
            nested += [word for flag, word in zip(group, group[1:]) if re.fullmatch(r'-l?c', flag) and ' ' in word
                       and PurePosixPath(group[0]).name in ('bash', 'sh', 'zsh')]
            for inner in [verdict, *map(self.shell, nested)]:
                if inner and inner[0] == 'deny':
                    return inner
                ask = ask or inner
        return ask

    def file(self, tool, details):
        name = details.get('file_path') or details.get('notebook_path') or details.get('path')
        if name and (self.touches_reserved(name) or tool == 'Grep' and self.contains_reserved(name)):
            return 'deny', RESERVED
        if name and self.touches_games(name):
            return 'deny', 'Refused: the private game folder is not readable with file tools.'
        return None


def decide(event, root):
    guard = Guard(root, event.get('cwd') or root)
    details = event.get('tool_input') or {}
    if event.get('tool_name') == 'Bash':
        return guard.shell(details.get('command', ''))
    return guard.file(event.get('tool_name'), details)


if __name__ == '__main__':
    verdict = decide(json.load(sys.stdin), Path(__file__).resolve().parents[2])
    if verdict:
        print(json.dumps({'hookSpecificOutput': {'hookEventName': 'PreToolUse', 'permissionDecision': verdict[0],
                                                 'permissionDecisionReason': verdict[1]}}))
