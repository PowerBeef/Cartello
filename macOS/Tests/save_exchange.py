"""Exchange generated save states with Cartello 1.0 in both directions.

The default 1.0 player comes from setup.py reference. With --released, use a signed 1.0 app instead. The test
signs a temporary copy without the sandbox and never changes the original.
"""
import argparse
import hashlib
import io
from pathlib import Path
import plistlib
import shutil
import struct
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZIP_ZSTANDARD, ZipFile

from compare_builds import REFERENCE
from graphics import run
from qualification import check, initialize
from smoke import MAPPED, mapped_test

PUBLIC = Path(__file__).resolve().parents[2] / 'target/Cartello.app'
SLOT = f'CARTELLO VIDEO TEST-{hashlib.sha256(mapped_test()).hexdigest().upper()}.state0'
PROGRESS = b'opaque progress\x00\xff'


def unsandboxed(app, folder):
    """Copy a released app and replace its signature. The executable code stays the same."""
    version = plistlib.loads((app / 'Contents/Info.plist').read_bytes())['CFBundleShortVersionString']
    check(version == '1.0.0', f'{app} is version {version}')
    subprocess.run(['codesign', '--verify', '--deep', '--strict', app], check=True)
    copy = folder / 'Released.app'
    shutil.copytree(app, copy, symlinks=True)
    for part in [*sorted((copy / 'Contents/Frameworks').glob('*.dylib')), copy / 'Contents/MacOS/CartelloPlayer', copy]:
        subprocess.run(['codesign', '-fs', '-', part], check=True, capture_output=True)
    return copy


def page(entries):
    """Return the offset of the guest data page and its source, copy and counter words."""
    marker = struct.pack('<2I', *MAPPED)
    check(entries['device'].count(marker) == 1, 'Mapped data page missing')
    offset = entries['device'].index(marker)
    return offset, struct.unpack_from('<3I', entries['device'], offset + 8)


def read(path):
    with ZipFile(path) as archive:
        check(sorted(archive.namelist()) == ['device', 'ra_state', 'rdp_state', 'saves'], 'Unexpected state members')
        return {name: archive.read(name) for name in archive.namelist()}


def mark(entries, value):
    """Plant a source word and progress bytes that the guest never writes itself."""
    offset, _ = page(entries)
    device = bytearray(entries['device'])
    struct.pack_into('<I', device, offset + 8, value)
    output = io.BytesIO()
    with ZipFile(output, 'w', compression=ZIP_ZSTANDARD) as archive:
        for name, data in (entries | dict(device=bytes(device), ra_state=PROGRESS)).items():
            archive.writestr(name, data)
    return output.getvalue()


def fresh(app, root, mb):
    state = play(app, root, mb)
    _, (source, copied, count) = page(state)
    check(source == copied == 0x11111111 and count, 'The guest never ran from mapped memory')
    return state


def play(app, root, mb, payload=None):
    """Optionally load a state, let the guest run, and return the state it saves."""
    game = initialize(root, image=mapped_test())
    if payload:
        slot = root / 'data/states' / SLOT
        slot.parent.mkdir(parents=True, exist_ok=True)
        slot.write_bytes(payload)
    result = run(app, game, 'kosmickrisp', root, fields=95, readback=False, save=True, load=payload is not None,
                 extra={'CARTELLO_TEST_4MB': '1'} if mb == 4 else {})
    check(not payload or result['load_count'] == 1 and not result['failed_loads'], 'Load was not acknowledged')
    slot = root / 'data/states' / SLOT
    check(slot.read_bytes() != payload, 'The slot was never rewritten')
    return read(slot)


def verify(before, after, value):
    """The restored guest must keep translating, counting and preserving opaque data."""
    _, (source, copied, count) = page(after)
    check(source == copied == value, 'Address translation did not survive the load')
    check(count > page(before)[1][2], 'The guest did not continue')
    check(after['ra_state'] == PROGRESS and after['saves'] == before['saves'], 'Saved progress changed')


def exchange(old, new, root, mb):
    for index, (writer, reader, name) in enumerate(((old, new, '1.0 to candidate'), (new, old, 'candidate to 1.0'))):
        folder = root / f'{mb}-{index}'
        state = fresh(writer, folder, mb)
        value = 0x5a5a0000 + mb + index
        verify(state, play(reader, folder, mb, mark(state, value)), value)
        print(f'{mb} MiB {name}: loaded, continued and saved', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--released', type=Path, help='signed Cartello 1.0 app')
    parser.add_argument('--write-fixtures', type=Path, metavar='FOLDER', help='write new 1.0 states, never replace')
    args = parser.parse_args()
    with TemporaryDirectory() as temp:
        root = Path(temp)
        old = unsandboxed(args.released, root) if args.released else REFERENCE
        for mb in (4, 8):
            if args.write_fixtures:
                state = fresh(old, root / str(mb), mb)
                with (args.write_fixtures / f'released-1.0-mapped-{mb}.zip').open('xb') as output:
                    output.write(mark(state, 0x5a5a0000 + mb))
                print(f'Wrote the {mb} MiB fixture', flush=True)
            else:
                exchange(old, PUBLIC, root, mb)


if __name__ == '__main__':
    main()
