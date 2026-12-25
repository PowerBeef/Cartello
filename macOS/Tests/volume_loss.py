"""Opt-in macOS volume loss test. Uses a new private image and synthetic game only."""
import errno
import os
from pathlib import Path
import plistlib
import subprocess
from tempfile import TemporaryDirectory, mkdtemp
from zipfile import ZipFile, ZIP_ZSTANDARD

from graphics import run
from qualification import check, initialize
from save_reliability import APP, LOAD, NEXT, PAUSE, RETRY, SAVE, marker, read_slot


def disk(*args):
    return subprocess.check_output(['/usr/bin/hdiutil', *args], timeout=30)


class TestVolume:
    def __init__(self, directory):
        self.image = directory / 'fixture.dmg'
        self.mount = directory / 'volume'

    def attached(self):
        # A volume label or a reused disk number is insufficient proof of ownership.
        images = plistlib.loads(disk('info', '-plist'))['images']
        return any(Path(image['image-path']).resolve() == self.image and
                   any(Path(part['mount-point']).resolve() == self.mount
                       for part in image.get('system-entities', []) if part.get('mount-point'))
                   for image in images if image.get('image-path'))

    def attach(self):
        self.mount.mkdir(exist_ok=True)
        check(not self.mount.is_mount() and not any(self.mount.iterdir()), 'Unexpected mount contents')
        disk('attach', '-nobrowse', '-noautoopen', '-owners', 'on', '-mountpoint', self.mount, self.image)
        check(self.mount.is_mount() and self.attached(), 'Unexpected fixture mount')

    def detach(self):
        check(self.mount.is_mount() and self.attached(), 'Refusing to detach unrelated media')
        disk('detach', self.mount)
        check(not self.mount.is_mount(), 'Fixture still mounted')


def fill_fixture(volume):
    """Exhaust only the small attached image. Never fill the host filesystem."""
    check(volume.mount.is_mount() and volume.attached(), 'Unexpected disk image')
    limits = os.statvfs(volume.mount)
    check(limits.f_blocks * limits.f_frsize <= 64 * 1024**2 and
          volume.mount.stat().st_dev != volume.image.stat().st_dev, 'Unexpected fixture geometry')
    filler = volume.mount / 'padding'
    with filler.open('xb', buffering=0) as stream:
        for size in (1024**2, 4096):
            block = bytes(size)
            for _ in range(128 * 1024**2 // size):
                if stream.tell() > 64 * 1024**2:
                    raise RuntimeError('Unexpected image size')
                try:
                    if not stream.write(block):
                        break
                except OSError as error:
                    if error.errno != errno.ENOSPC:
                        raise
                    break
    check(os.statvfs(volume.mount).f_bavail == 0, 'Fixture still has free space')
    return filler


def exercise_space(session, volume, old, destination, offset, expected):
    destination.write_bytes(old)
    events = []
    filler = None

    def commands(index):
        nonlocal filler
        if index == 15:
            filler = fill_fixture(volume)
            return bytes([PAUSE, NEXT, SAVE, PAUSE])
        if events == ['pending'] and filler is not None:
            check(destination.read_bytes() == old, 'Out-of-space failure damaged the prior state')
            filler.unlink()
            filler = None
            return bytes([RETRY])
        return None

    run(**session, fields=140, load=True, field_commands=commands, on_save_status=events.append)
    check(events == ['pending', 'recovered'], f'Unexpected space recovery: {events}')
    _, parts, _ = read_slot(session['root'], 1)
    check(parts['device'][offset] == expected and parts['ra_state'] == b'\x00Cartello\xff',
          'Out-of-space retry lost the queued state')
    check(not list(destination.parent.glob('.cartello-*.tmp')), 'Leaked out-of-space staging file')
    print('Preserved the prior slot on a full disk image and saved after freeing space.')


def exercise(root, volume):
    game = initialize(root)
    media = volume.mount / game.name
    media.write_bytes(game.read_bytes())
    (root / 'data').mkdir()
    for name in ('states', 'saves'):
        directory = volume.mount / name
        directory.mkdir()
        (root / 'data' / name).symlink_to(directory, target_is_directory=True)
    session = dict(app=APP, game=media, driver='kosmickrisp', root=root, readback=False)
    run(**session, fields=75, save=True)
    source, parts, offset = read_slot(root, 0)
    old = source.read_bytes()
    destination = source.with_suffix('.state1')
    destination.write_bytes(old)
    device = bytearray(parts['device'])
    device[offset] ^= 0x5a
    parts['device'] = device
    parts['ra_state'] = b'\x00Cartello\xff'
    with ZipFile(source, 'w', compression=ZIP_ZSTANDARD) as archive:
        for name, value in parts.items():
            archive.writestr(name, value)
    eeprom = root / 'data/saves' / source.with_suffix('.eep').name
    progress = bytes([0x71]) * 2048
    eeprom.write_bytes(progress)
    events = []
    detached = False
    attempted = False
    restored = False

    def commands(index):
        nonlocal detached, attempted, restored
        # Mount calls block the reader while the player advances. Drive the
        # next action from SAVE notifications instead of assuming fixed ticks.
        if index == 15:
            volume.detach()
            check(not media.exists() and not destination.exists(), 'Fixture still available')
            detached = True
            return bytes([PAUSE, NEXT, SAVE, PAUSE])
        if detached and events and not attempted:
            check(events[0] == 'pending', 'Missing save pending warning')
            attempted = True
            return bytes([LOAD])
        if attempted and len(events) >= 2 and not restored:
            volume.attach()
            check(destination.read_bytes() == old, 'Disconnected save replaced the good copy')
            check(eeprom.read_bytes() == progress, 'Cartridge data changed on reconnect')
            restored = True
            return bytes([RETRY])
        return None

    result = run(**session, fields=270, load=True, field_commands=commands, on_save_status=events.append)
    check(result['load_count'] == result['failed_loads'] == 1, 'Pending save did not block the stale load')
    check(restored and events == ['pending', 'pending', 'recovered'], f'Missing recovery notification: {events}')
    check(marker(root, 1) == device[offset] and read_slot(root, 1)[1]['ra_state'] == parts['ra_state'],
          'Lost the pending state or opaque progress')
    check(not list(source.parent.glob('.cartello-*.tmp')), 'Abandoned staging files')
    result = run(**session, fields=80, field_commands=lambda i: bytes([NEXT, LOAD]) if i == 14 else None)
    check(result['load_count'] == 1 and not result['failed_loads'], 'Reopen after reconnect failed')
    check(eeprom.read_bytes() == progress, 'Newer cartridge data was overwritten')
    print('Recovered a queued slot and reopened the game after a disk-image detach and remount.')
    exercise_space(session, volume, old, destination, offset, device[offset])
    check(eeprom.read_bytes() == progress, 'Out-of-space retry changed newer cartridge progress')


def main():
    # Keep the mount outside every auto-cleaned directory. Never traverse a
    # mount during cleanup, even on failed detach or unexpected system state.
    directory = Path(mkdtemp(prefix='cartello-drive-')).resolve()
    volume = TestVolume(directory)
    try:
        disk('create', '-size', '64m', '-fs', 'HFS+', '-volname', 'CartelloFixture',
             volume.image)
        volume.attach()
        with TemporaryDirectory() as folder:
            exercise(Path(folder), volume)
    finally:
        if volume.mount.is_mount():
            volume.detach()
        if volume.mount.exists():
            volume.mount.rmdir()
        if volume.image.exists() and not volume.attached():
            volume.image.unlink()
        directory.rmdir()


if __name__ == '__main__':
    main()
