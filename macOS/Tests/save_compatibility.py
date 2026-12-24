"""Verify state interchange with a previous Cartello build on a synthetic framebuffer."""
import argparse
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile, ZIP_ZSTANDARD

from graphics import run
from qualification import FILL, MUTATION, check, initialize

PUBLIC = Path(__file__).resolve().parents[2] / "target/Cartello.app"


def verify(previous, current, small):
    with TemporaryDirectory() as directory:
        root = Path(directory)
        game = initialize(root)
        options = dict(game=game, root=root, driver="kosmickrisp", fields=85,
                       readback=False, save=True, extra={"CARTELLO_TEST_4MB": "1"} if small else {})
        run(app=previous, **options)
        state, = (root / "data/states").glob("*.state0")
        with ZipFile(state) as archive:
            entries = {name: archive.read(name) for name in archive.namelist()}
        check(set(entries) == {"device", "saves", "rdp_state", "ra_state"}, "Unexpected state layout")
        check(entries["device"].count(FILL) == 1, "Missing source framebuffer")
        entries["device"] = entries["device"].replace(FILL, MUTATION)
        entries["ra_state"] = b"opaque progress\x00\xff"
        with ZipFile(state, "w", compression=ZIP_ZSTANDARD) as archive:
            for name, data in entries.items():
                archive.writestr(name, data)

        for app in (current, previous):
            before = state.read_bytes()
            run(app=app, load=True, **options)
            check(before != state.read_bytes(), "Save slot was not rewritten")
            with ZipFile(state) as archive:
                check(set(archive.namelist()) == set(entries), "State members changed")
                check(MUTATION in archive.read("device"), "Framebuffer was not restored")
                for name in ("saves", "rdp_state"):
                    check(archive.read(name) == entries[name], f"Unexpected change to {name}")
                if app == current:
                    check(archive.read("ra_state") == entries["ra_state"], "Lost opaque progress")
        print("Previous → current → previous state transfer passed", "4 MiB" if small else "8 MiB")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--previous", required=True, type=Path)
    parser.add_argument("--current", type=Path, default=PUBLIC)
    args = parser.parse_args()
    if args.previous.samefile(args.current):
        parser.error("Choose two distinct app bundles")
    for small in (False, True):
        verify(args.previous.resolve(), args.current.resolve(), small)
