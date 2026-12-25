"""Exercise only generated invalid inputs against the public helper, before SDL starts."""
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from smoke import video_test


def main():
    player = Path(__file__).resolve().parents[2] / "target/Cartello.app/Contents/MacOS/CartelloPlayer"
    settings = dict(upscale=1, crt=False, vsync=False, widescreen=False, fullscreen=False,
                    integer_scaling=False, ssaa=False, overclock=False, rewind=False, volume=0,
                    players=1, deadzone=10, rumble=False, swapAB=False, keyboardOnly=True)
    with TemporaryDirectory() as temp:
        base = Path(temp)
        (base / ".cartello-test").touch()
        env = {k: v for k, v in os.environ.items() if not k.startswith("CARTELLO_")}
        env["CARTELLO_TEST_DATA"] = temp
        small = base / "short.z64"
        small.write_bytes(video_test()[:4095])
        big = base / "large.z64"
        with big.open("wb") as out:
            out.write(video_test()[:4096])
            out.truncate(256 * 1024 * 1024 + 1)
        unknown = base / "unsupported-save.z64"
        header = bytearray(video_test())
        header[0x3c:0x3e] = b"ED"
        header[0x3f] = 0xf0
        unknown.write_bytes(header)
        member = base / "member.BiN"
        member.write_bytes(video_test())
        subprocess.run(["/usr/bin/zip", "-q", "-P", "fixture", "locked.zip", member.name],
                       cwd=base, check=True)
        with ZipFile(base / "truncated.zip", "w") as archive:
            archive.writestr("First.bIn", small.read_bytes())
            archive.writestr("Second.z64", member.read_bytes())
        for ext in ("7z", "zip"):
            (base / ("broken." + ext)).write_bytes(b"not an archive")
        with ZipFile(base / "many.zip", "w") as archive:
            archive.writestr(member.name, member.read_bytes())
            for i in range(4096):
                archive.writestr(f"{i}.txt", b"")
        tests = [base / "removed.z64", small, big, unknown, *base.glob("*.zip"), base / "broken.7z"]
        for file in tests:
            result = subprocess.run([player, file, json.dumps(settings), "kosmickrisp"], env=env,
                                    stdin=subprocess.DEVNULL, capture_output=True, timeout=15)
            if result.returncode != 1 or b"CARTELLO_READY" in result.stdout:
                raise RuntimeError(f"{file.name} returned {result.returncode}")
        if any(any((base / "data" / name).iterdir()) for name in ("saves", "states")):
            raise AssertionError("unexpected files")
        print(f"Rejected {len(tests)} missing, invalid, encrypted, oversized or truncated games without writing saves.")


if __name__ == "__main__":
    main()
