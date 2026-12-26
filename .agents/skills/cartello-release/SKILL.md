---
name: cartello-release
description: Prepare a Cartello release. Covers save compatibility, public packaging, signing, notarization and the GitHub draft. Runs only when the user asks for it by name.
disable-model-invocation: true
---

Follow macOS/Release.md. Building, signing, drafting and publishing are separate steps. Each of the last three needs its own go-ahead from the user in this session.

1. Confirm the branch is reviewed and merged and that `cartello-perf` has a before and after result for every core change since the last release. A missing result or an unexplained `slower` verdict from `macOS/Tests/compare_builds.py` blocks the release.
2. Run `python3 -B macOS/Tools/check.py release` in a logged-in desktop session. It covers formatting, tests, both RustSec audits, both app variants, the public archive, updater, sandbox, saves and synthetic graphics.
3. Check the save evidence. `macOS/Tests/save_compatibility.py` must load and save each immutable fixture twice at 4 and 8 MiB. Keep the four members `device`, `saves`, `rdp_state` and `ra_state`. Restore into a fresh disposable directory each time. Then run `python3 -B macOS/Tests/save_exchange.py --released /Applications/Cartello.app`, with the released 1.0 app installed, to exchange new saves in both directions.
4. Check that the public archive contains only the public app and its approved runtime. Never package an internal or profile build.
5. Run `python3 -B macOS/Dependencies/release.py doctor`. Then continue with `qualify`, `distribute` and `draft` from macOS/Release.md, stopping for approval before `distribute`, before `draft` and before publication.

Block the release on missing or changed fixture evidence, state loss, a public MoltenVK path, fallback after a forced failure or unexpected libraries. Report the exact failing stage. Never touch installed saves or migration sources. Credentials and signed output stay outside the checkout.
