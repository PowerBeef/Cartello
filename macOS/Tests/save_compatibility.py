"""Load reviewed, synthetic v1 state archives with the candidate only."""
import argparse
import hashlib
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from graphics import run
from qualification import MUTATION, check, initialize
import save_exchange

PUBLIC = Path(__file__).resolve().parents[2] / 'target/Cartello.app'
FIXTURES = Path(__file__).with_name('Fixtures')
DIGESTS = {
    4: '39662491be5a69e959f64a66fce2de5197f2183c9011b4e5b938bd925af667bb',
    8: '83e0d5d8f0fc3a6339f67ccc45bbc91aaf91e50e5dee25b0c5edc34b3ad82cac',
}
# Written by the signed 1.0 app while the guest ran from mapped memory.
RELEASED = {
    4: '68eb74509ffc7bec2eacb6f2fec02d6fd2ceb51cd28b7e21272d52f7a9019356',
    8: 'd14b123d9514c689bf6d694125e33586041494ab9cdc7e03147159ff7e99b6ec',
}
SLOT = 'CARTELLO VIDEO TEST-72EC5616E81966AAF7453C459531780A9F03C5E5A9A5D2794F9F602E8F660A10.state0'


def read_state(path, mb):
    with ZipFile(path) as archive:
        check(sorted(archive.namelist()) == ['device', 'ra_state', 'rdp_state', 'saves'],
              'Missing, extra or duplicate ZIP member')
        check(all(entry.file_size < 20 * 1024**2 for entry in archive.infolist()), 'Oversize test member')
        data = {name: archive.read(name) for name in archive.namelist()}
    check(len(data['rdp_state']) == 266800 + mb * 524288, 'Unexpected v1 renderer layout')
    check(data['device'].count(MUTATION) == 1, 'Synthetic restored framebuffer missing')
    check(data['ra_state'] == b'opaque progress\x00\xff', 'Offline progress lost')
    return data


def fixture(mb):
    path = FIXTURES / f'format-v1-{mb}.zip'
    check(hashlib.sha256(path.read_bytes()).hexdigest() == DIGESTS[mb], 'Modified state fixture')
    return path, read_state(path, mb)


def verify(current, mb):
    source, expected = fixture(mb)
    with TemporaryDirectory() as directory:
        root = Path(directory)
        game = initialize(root)
        state = root / 'data/states' / SLOT
        state.parent.mkdir(parents=True)
        state.write_bytes(source.read_bytes())
        for _ in range(2):
            before = state.read_bytes()
            result = run(current, game, 'kosmickrisp', root, fields=95, readback=False,
                         save=True, load=True, extra={'CARTELLO_TEST_4MB': '1'} if mb == 4 else {})
            check(result['load_count'] == 1 and result['failed_loads'] == 0, 'Load not acknowledged')
            check(before != state.read_bytes(), 'Slot was never rewritten')
            actual = read_state(state, mb)
            for name in ('saves', 'rdp_state', 'ra_state'):
                check(actual[name] == expected[name], f'{name} changed')
    print(f'v1 {mb} MiB synthetic restore, save and continuation passed')


def verify_released(current, mb):
    path = FIXTURES / f'released-1.0-mapped-{mb}.zip'
    payload = path.read_bytes()
    check(hashlib.sha256(payload).hexdigest() == RELEASED[mb], 'Modified state fixture')
    with TemporaryDirectory() as directory:
        actual = save_exchange.play(current, Path(directory), mb, payload)
        save_exchange.verify(save_exchange.read(path), actual, 0x5a5a0000 + mb)
    print(f'Cartello 1.0 {mb} MiB mapped-memory state restored, continued and saved')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    for size in DIGESTS:
        verify(PUBLIC, size)
        verify_released(PUBLIC, size)
