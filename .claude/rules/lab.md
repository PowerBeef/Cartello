---
paths:
  - "macOS/Native/**"
  - "src/native_lab.rs"
  - "src/device/bus/**"
  - "docs/n64/**"
---

# Native worker (frozen)

- Do not edit or run the worker without an explicit request that names the experiment. Editing its documentation does not resume it. Use the `cartello-lab` skill when it is resumed.
- The paused source is tagged `checkpoint/native-core-2026-12-26`. Preserve the existing logs. Distinguish completed, interrupted, blocked and unstarted cases.
- Keep the experimental code isolated until the acceptance gates in `docs/n64/native-progress.md` pass. Never move its entitlements, adapters or drivers into the public app.
- Keep the private dossier, manual mirrors, source checkouts and reserved cases out of Git.
- Hardware research in `docs/n64` also serves the product. Record the edition and section of each manual.
