---
name: cartello-compatibility
description: Check Cartello save-state round trips, legacy data preservation, public KosmicKrisp isolation, internal MoltenVK tests and public packaging before a release.
---

Read AGENTS.md. Use a known previous signed public Cartello.app in a separate location. Preserve it before rebuilding. Do not use a duplicate of the new candidate as the previous version.

1. Run `./macOS/build.sh test`, `./macOS/build.sh`, `./macOS/build.sh internal test` and `./macOS/build.sh internal`. Check renderer routing and legacy settings tests.
2. Run `python3 -B macOS/Tests/save_compatibility.py --previous "$PREVIOUS_APP"`. Check previous → current → previous at both 4 and 8 MiB. Verify device framebuffer restoration, saves, rdp_state and opaque ra_state. Use only disposable fixtures.
3. Run `python3 -B macOS/Tests/smoke.py`, then `python3 -B macOS/Tests/smoke.py --app target/internal/Cartello.app --internal`. Run `python3 -B macOS/Tests/qualification.py` for cross-driver restores, cache independence, fault injection and image equivalence.
4. Run `python3 -B macOS/Tests/qualification.py --only validation`. Audit and archive with `python3 -B macOS/Dependencies/archive.py`. Verify the public ZIP contains only the public app and its approved runtime. Never package the internal or profile builds.

Block release on missing prior-version evidence, state loss, a public MoltenVK path, fallback after a forced failure or unexpected libraries. Report the exact failing stage. Leave original saves and migration sources untouched.
