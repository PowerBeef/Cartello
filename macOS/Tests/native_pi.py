"""Replay pinned hardware component data through the native PI grant path."""
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
import os
import subprocess

from native_player import build

# Concatenated, ascending even destinations at rasky/n64_pi_dma_test fea460b.
DIGEST = 'b665612dfb2301053e9d1ca5d7d9651a87004cd4934050ac45857e4d7f00d11c'


def stage(source, target):
    digest = sha256()
    target.mkdir()
    for offset in range(0x780, 0x800, 2):
        name = f'pidma_ram{offset:x}_rom0.log'
        data = (source/name).read_bytes()
        if len(data) != 383*1040:
            raise ValueError(f'Invalid capture length for {name}')
        digest.update(data)
        (target/name).write_bytes(data)
    if digest.hexdigest() != DIGEST:
        raise ValueError('Expected unchanged PI captures from fea460b')


def main():
    with TemporaryDirectory() as tmp:
        root = Path(tmp)
        stage(Path(os.environ['CARTELLO_PI_CAPTURE']), root/'data')
        exe = build(root)
        for mb in (4, 8):
            work = root/str(mb)
            work.mkdir()
            (work/'.cartello-test').touch()
            env = dict(HOME=str(work), PATH='/usr/bin:/bin', TMPDIR=str(root),
                       CARTELLO_TEST_DATA=str(work), CARTELLO_PI_CAPTURE=str(root/'data'))
            output = subprocess.check_output([exe, str(mb)], env=env, cwd=work, text=True, timeout=90)
            if 'PASS native PI 24512 records and 8064 timing deltas' not in output.splitlines():
                raise ValueError('Incomplete native hardware sweep')
            print(mb, 'MiB', output.strip())


if __name__ == '__main__':
    main()
