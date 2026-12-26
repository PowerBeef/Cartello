---
name: cartello-compatibility
description: Check Cartello save-state round trips, legacy data preservation, public KosmicKrisp isolation, internal MoltenVK tests and public packaging before a release.
---

Read AGENTS.md. Use the immutable synthetic archives and the current build. Use ares alone for separate game behavior checks.

Use a fresh directory for each restore. Keep the four members `device`, `saves`, `rdp_state` and `ra_state` under the existing format contract. For Controller Pak investigations, work only on a disposable single-bank copy. Verify the other ports and reopen the returned copy without touching installed saves.

1. Run `./macOS/build.sh test`, `./macOS/build.sh`, `./macOS/build.sh internal test` and `./macOS/build.sh internal`. Check renderer routing and legacy settings tests.
2. Run `python3 -B macOS/Tests/save_compatibility.py`. Check two restore and save cycles at both 4 and 8 MiB. Verify device framebuffer restoration, saves, rdp_state and opaque ra_state. Use only disposable fixtures.
3. Run `python3 -B macOS/Tests/smoke.py`, then `python3 -B macOS/Tests/smoke.py --app target/internal/Cartello.app --internal`. Run `python3 -B macOS/Tests/qualification.py` for candidate restores, cache independence, fault injection and image equivalence.
4. Run `python3 -B macOS/Tests/qualification.py --only validation`. Audit and archive with `python3 -B macOS/Dependencies/archive.py`. Verify the public ZIP contains only the public app and its approved runtime. Never package the internal or profile builds.

Block release on missing or changed fixture evidence, state loss, a public MoltenVK path, fallback after a forced failure or unexpected libraries. Report the exact failing stage. Leave original saves and migration sources untouched.
