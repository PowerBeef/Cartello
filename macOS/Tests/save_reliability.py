"""Exercise the public player's actual slot, pause, rewind and cheat commands with synthetic data."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile, ZIP_ZSTANDARD

from cheats import APP, ID
from graphics import run
from qualification import FILL, check, initialize

SAVE, LOAD, REWIND, PAUSE, RETRY, NEXT, RELOAD, BUTTON = 1, 2, 5, 6, 8, 11, 14, 15
ADDRESS = 0xdd542 ^ 3  # Little-endian byte lane of the catalog's Infinite Lives code.


def read_slot(root, slot):
    path, = (root / "data/states").glob(f"*.state{slot}")
    with ZipFile(path) as archive:
        check(sorted(archive.namelist()) == ["device", "ra_state", "rdp_state", "saves"],
              f"Unexpected slot {slot} layout")
        parts = {name: archive.read(name) for name in archive.namelist()}
    start = parts["device"].index(FILL) - 0x100000
    check(start > 0, "Synthetic framebuffer missing")
    return path, parts, start + ADDRESS


def marker(root, slot):
    _, parts, offset = read_slot(root, slot)
    return parts["device"][offset]


def exercise_slots(root):
    game = initialize(root)
    session = dict(app=APP, game=game, root=root, driver="kosmickrisp", readback=False)
    # Populate every slot without advancing the guest in between.
    commands = bytes([PAUSE, SAVE] + [NEXT, SAVE] * 9 + [LOAD])
    result = run(**session, fields=50, field_commands=lambda i: commands if i == 16 else None)
    check(result["load_count"] == 1, "Immediate load after saving slot 9 failed")
    for slot in range(10):
        path, parts, offset = read_slot(root, slot)
        device = bytearray(parts["device"])
        device[offset] = 10 + slot
        parts["device"] = device
        parts["ra_state"] = bytes([slot, 0, 255])
        # Model an older state captured during the one-second dirty interval.
        # The first postcard field is the EEPROM vector, followed by a bool.
        saves = bytearray(parts["saves"])
        check(saves[:2] == b"\x80\x10", "Expected padded 2 KiB EEPROM")
        saves[2] = 10 + slot
        saves[2 + 2048] = 1
        parts["saves"] = saves
        with ZipFile(path, "w", compression=ZIP_ZSTANDARD) as archive:
            for name, value in parts.items():
                archive.writestr(name, value)
    eeprom = root / "data/saves" / path.with_suffix(".eep").name
    recent = bytes([0x5c]) * 2048
    eeprom.write_bytes(recent)

    def restore(i):
        if 12 <= i < 112 and (i - 12) % 10 == 0:
            # Loading resumes the player. Pause it again to save what it actually restored.
            return bytes([PAUSE] + ([NEXT] if i > 12 else []) + [LOAD, PAUSE, SAVE, PAUSE])
        return None

    result = run(**session, fields=135, field_commands=restore)
    check(result["load_count"] == 10 and not result["failed_loads"], "Wrong load count")
    for slot in range(10):
        path, parts, offset = read_slot(root, slot)
        check(parts["device"][offset] == 10 + slot, f"Slot {slot} crossed timelines")
        check(parts["ra_state"] == bytes([slot, 0, 255]), "Opaque progress changed")
        check(parts["saves"][2] == 10 + slot and parts["saves"][2050] == 0,
              "Old pending flag survived a load")
    check(eeprom.read_bytes() == recent, "An older slot overwrote newer cartridge data")
    print("All ten slots preserved separate RAM, cartridge data and opaque progress.", flush=True)

    # Load slot 0, then refuse a replacement of slot 1. Even though slot 2 is
    # readable, the player must not switch timelines until retry succeeds.
    protected, _, _ = read_slot(root, 1)
    previous = protected.read_bytes()
    protected.chmod(0o400)
    events = []

    def retry(i):
        if i == 14:
            return bytes([PAUSE, NEXT, SAVE, PAUSE])
        if i == 35:
            return bytes([NEXT, LOAD])
        if i == 60:
            check(protected.read_bytes() == previous, "Failed write damaged a slot")
            protected.chmod(0o600)
            return bytes([RETRY])
        if i == 85:
            return bytes([NEXT, SAVE])
        return None

    result = run(**session, fields=115, load=True, field_commands=retry, on_save_status=events.append)
    check(result["failed_loads"] == result["load_count"] == 1, "Pending save did not block a load")
    check(events and events[0] == "pending" and events[-1] == "recovered", "No save recovery")
    check(marker(root, 1) == marker(root, 3) == 10, "Lost the queued or the running state")
    print("Blocked a stale load during a failed save and retried successfully.", flush=True)

    # A failed load must leave the player running and a neighboring slot usable.
    path, _, _ = read_slot(root, 0)
    broken = path.read_bytes()[:96]
    path.write_bytes(broken)
    commands = {12: bytes([LOAD]), 32: bytes([NEXT, LOAD]), 55: bytes([NEXT, SAVE])}
    result = run(**session, fields=90, field_commands=commands.get)
    check(result["failed_loads"] == result["load_count"] == 1, "Unexpected recovery after truncation")
    check(path.read_bytes() == broken and marker(root, 2) == 10, "Lost state after a damaged load")
    check(eeprom.read_bytes() == recent, "Recovery modified cartridge progress")
    print("Rejected a truncated slot and successfully loaded and re-saved its neighbor.", flush=True)

    # Repack a valid ZIP that ends mid-device, inside RDRAM. A failure
    # this late must discard the partial spare and leave the running game alone.
    path, parts, offset = read_slot(root, 2)
    parts["device"] = parts["device"][:offset] + b"\xee"
    with ZipFile(path, "w", compression=ZIP_ZSTANDARD) as archive:
        for name, value in parts.items():
            archive.writestr(name, value)
    commands = {12: bytes([NEXT, LOAD]), 32: bytes([NEXT, LOAD]), 55: bytes([NEXT, NEXT, SAVE])}
    result = run(**session, fields=90, field_commands=commands.get)
    check(result["failed_loads"] == result["load_count"] == 1 and marker(root, 4) == 10,
          "A partial decode changed the next save")
    print("Discarded a partially decoded device while preserving the running game.", flush=True)


def exercise_rewind(root):
    game = initialize(root)
    data = bytearray(game.read_bytes())
    data[0x10:0x18] = bytes.fromhex("001A3BD0 AFB3DE1A")
    data[0x3e] = 0x46
    game.write_bytes(data)
    profile = root / "config/Cheats" / (ID.replace(":", "") + ".json")
    profile.parent.mkdir(parents=True)

    def select(lives):
        choice = {"Infinite\\Lives": f"{lives} Lives"} if lives else {}
        if lives:
            choice["Custom\\Pulse"] = None
        profile.write_text(json.dumps({"selected": choice, "custom": {"Custom\\Pulse": ["880DD549 00BE"]}}))

    select(99)

    def change(i):
        if i in (76, 90):
            select(3 if i == 76 else None)
            return bytes([PAUSE, RELOAD, PAUSE])
        return {98: bytes([SAVE]), 106: bytes([REWIND]), 111: bytes([BUTTON]),
                116: bytes([PAUSE, NEXT, SAVE, PAUSE])}.get(i)

    run(APP, game, "kosmickrisp", root, fields=136, options={"rewind": True},
        readback=False, field_commands=change)
    check(marker(root, 0) == 3 and marker(root, 1) == 99, "Rewind did not restore the first snapshot")
    _, parts, offset = read_slot(root, 1)
    check(parts["device"][offset - ADDRESS + (0xdd549 ^ 3)] != 0xbe, "Rewind re-enabled a button code")
    check(json.loads(profile.read_text())["selected"] == {}, "Rewind changed cheat preferences")
    # Create a rewind point on the initial timeline. Load slot 0 and immediately
    # rewind. The first timeline must no longer be reachable.
    commands = {80: bytes([LOAD]), 89: bytes([REWIND]), 99: bytes([NEXT, SAVE])}
    result = run(APP, game, "kosmickrisp", root, fields=116, options={"rewind": True},
                 readback=False, field_commands=commands.get)
    check(result["load_count"] == 1 and marker(root, 1) == 3, "Rewind returned to a discarded timeline")
    print("Rewound across cheat changes and cleared the old timeline on a slot load.", flush=True)


if __name__ == "__main__":
    for exercise in (exercise_slots, exercise_rewind):
        with TemporaryDirectory() as folder:
            exercise(Path(folder))
