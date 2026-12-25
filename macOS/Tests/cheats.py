"""Exercise real selections and pause commands on Cartello's synthetic video fixture."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile, ZIP_ZSTANDARD

from graphics import run
from qualification import FILL, check, initialize

APP = Path(__file__).resolve().parents[2] / "target/Cartello.app"
ID = "001A3BD0-AFB3DE1A-C:46"


def exercise(root):
    game = initialize(root)
    # Match a real catalog entry using only header fields, never commercial game data.
    data = bytearray(game.read_bytes())
    data[0x10:0x18] = bytes.fromhex("001A3BD0 AFB3DE1A")
    data[0x3e] = 0x46
    game.write_bytes(data)
    folder = root / "config/Cheats"
    folder.mkdir(parents=True)
    profile = folder / (ID.replace(":", "") + ".json")
    legacy = root / "config/cheats.json"
    previous = json.dumps({"cheats": {ID: {"Infinite\\Lives": "3 Lives"}}}).encode()
    legacy.write_bytes(previous)
    options = dict(app=APP, game=game, driver="kosmickrisp", root=root, fields=80,
                   readback=False, save=True)

    def read():
        state, = (root / "data/states").glob("*.state0")
        with ZipFile(state) as archive:
            parts = {name: archive.read(name) for name in archive.namelist()}
        memory = parts["device"]
        start = memory.index(FILL) - 0x100000
        check(start > 0, "Missing synthetic RDRAM")
        return state, parts, start

    run(**options)
    _, parts, start = read()
    check(parts["device"][start + (0xdd542 ^ 3)] == 3, "Legacy cheat did not run")

    def change(index):
        if index == 12:
            profile.write_text(json.dumps({
                "selected": {"Infinite\\Lives": "99 Lives", "Have\\Full Portrait": None,
                             "Custom\\Pulse": None, "Custom\\Repeat": None},
                "custom": {"Custom\\Pulse": ["880DD549 00BE"],
                           "Custom\\Repeat": ["50000302 0001", "810DD550 1234"]}}))
            # Pause, reload at the field boundary, press GameShark, then resume.
            return bytes([6, 14, 15, 6])
        return b""

    run(**options, field_commands=change)
    state, parts, start = read()
    device = bytearray(parts["device"])
    for address, value in ((0xdd542, 99), (0xdd514, 255), (0xdd549, 190), (0xdd555, 0x36)):
        check(device[start + (address ^ 3)] == value, f"Wrong cheat result at {address:x}")
        device[start + (address ^ 3)] = 0
    print("Verified catalog, options, live pause reload, GameShark button and repeated writes.")

    # Set the test bytes to zero while leaving the old cheat list in the serialized state.
    # Loading this slot with an explicit disable must not run that list again.
    parts["device"] = device
    with ZipFile(state, "w", compression=ZIP_ZSTANDARD) as archive:
        for name, value in parts.items():
            archive.writestr(name, value)
    profile.write_text('{"selected":{},"custom":{}}')
    run(**options, load=True)
    _, parts, start = read()
    check(parts["device"][start + (0xdd542 ^ 3)] == 0, "Old state re-enabled cheats")
    check(legacy.read_bytes() == previous, "Legacy settings changed")
    print("Verified disabled cheats stay off after loading an older state.")


if __name__ == "__main__":
    with TemporaryDirectory() as folder:
        exercise(Path(folder))
