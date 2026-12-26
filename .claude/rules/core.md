---
paths:
  - "src/**"
  - "build.rs"
  - "Cargo.toml"
  - "macOS/Benchmarks/**"
  - "macOS/Tests/*.py"
---

# Emulated device and saves

- Support a behavior change with a manual section, a published measurement or a fresh ares replay, plus a generated test. The project has no physical N64, so record gaps plainly.
- Treat `src/device/cpu*`, `src/device/memory.rs`, `src/device/rsp*` and the per-field loop as hot paths. Removing a shortcut there is a speed change. Measure it.
- Predictions derived from other software stay local. Verify them with generated guests.
- Freeze revisions, inputs and criteria before opening a held-out case. A case used for tuning becomes a development case. Never combine results from different candidates or count a reused capture as another trial.
- Save states keep four members: `device`, `saves`, `rdp_state` and `ra_state`. Preserve opaque `ra_state` when offline. A change to the serialized device needs a version decision and a new reviewed fixture. The existing fixtures are immutable. Check saves with `python3 -B macOS/Tests/save_compatibility.py`.
- Drain pending writes before the player closes.
- Standard output carries `CARTELLO_V1` messages in the player. Print diagnostics to standard error.
- Code under `cartello_native` belongs to the lab. See `lab.md`.
