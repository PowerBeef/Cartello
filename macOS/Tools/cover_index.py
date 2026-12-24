"""Refresh the offline list of n64-tools front-cover paths without fetching artwork."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile

REVISION = "1ac11a23a686855ab364b145027186f2f3060658"
REPO = "https://github.com/n64-tools/n64-flashcart-menu-metadata.git"


def generate(repo, output):
    tree = subprocess.check_output(["git", "-C", repo, "ls-tree", "-r", "--name-only",
                                    REVISION, "metadata"]).decode().splitlines()
    # The repository also supplies shared fronts in some three-character directories.
    codes = sorted("".join(p.split("/")[1:-1]) for p in tree
                   if re.fullmatch(r"metadata/(?:[A-Z0-9]/){3,4}boxart_front\.png", p))
    if not codes or len(set(codes)) != len(codes):
        raise ValueError("Missing or duplicate cover paths")
    output.mkdir(parents=True, exist_ok=True)
    index = {"revision": REVISION, "fronts": codes}
    (output / "FrontCovers.json").write_text(json.dumps(index, indent=2) + "\n", encoding="utf-8")
    print(f"Indexed {len(codes)} n64-tools front covers")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=Path(__file__).resolve().parents[1] / "Covers")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(["git", "init", "-q", tmp], check=True)
        subprocess.run(["git", "-C", tmp, "fetch", "--quiet", "--depth=1",
                        "--filter=blob:none", REPO, REVISION], check=True)
        generate(tmp, args.output)


if __name__ == "__main__":
    main()
