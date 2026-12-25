"""Measure repeated manual saves and restores in the internal profile player."""
from argparse import ArgumentParser
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory

from gameplay import APP
from graphics import run
from qualification import check, initialize
from save_reliability import LOAD, PAUSE, SAVE, read_slot


def measure(app, root, command):
    game = initialize(root)
    settings = dict(app=app, game=game, root=root, driver="kosmickrisp", readback=False,
                    uncapped=True, options={"vsync": False})
    run(**settings, fields=90, save=True)
    slot, _, _ = read_slot(root, 0)
    before = slot.read_bytes()
    actions = {index: (bytes([LOAD]) if command == LOAD else bytes([PAUSE, SAVE, PAUSE]))
               for index in range(60, 1500, 60)}
    writes = []

    def schedule(index):
        if command == SAVE and index - 30 in actions:
            info = slot.stat()
            writes.append((info.st_ino, info.st_mtime_ns))
        return actions.get(index)

    row = run(**settings, fields=1500, load=True, field_commands=schedule, timeout=120)
    if command == SAVE:
        check(len(set(writes)) == len(actions), "Missed a paused save")
    expected = 1 + (len(actions) if command == LOAD else 0)
    check(row["load_count"] == expected and not row["failed_loads"], "State restore failed")
    check((slot.read_bytes() == before) == (command == LOAD), "Unexpected slot contents")
    read_slot(root, 0)
    samples = [s for s in row["samples"] if 120 <= s["field"] < 1500]
    check(len(samples) >= 20, "Use ./macOS/build.sh profile")
    for key in ("footprint", "tracked"):
        values = [s[key] / 2**20 for s in samples]
        first, last = median(values[:6]), median(values[-6:])
        print(f"{key} in MiB, first {first:.1f}, last {last:.1f}, change {last-first:+.1f}", flush=True)


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--app", type=Path, default=APP)
    args = parser.parse_args()
    for mode in (LOAD, SAVE):
        print("24 disk loads" if mode == LOAD else "24 paused saves", flush=True)
        with TemporaryDirectory() as folder:
            measure(args.app.resolve(), Path(folder), mode)
