---
paths:
  - "parallel-rdp/**"
  - "src/ui/video.rs"
  - "data/shader/**"
  - "macOS/Dependencies/Vulkan.lock.json"
  - "macOS/Dependencies/prepare.py"
  - "macOS/Dependencies/package.py"
  - "macOS/Dependencies/shaders.py"
---

# Renderer and drivers

- KosmicKrisp is the only public driver. The public player rejects MoltenVK requests and reports a startup error without changing drivers. Internal and profile builds use `CARTELLO_INTERNAL` in Swift and the `internal-moltenvk` Cargo feature.
- ParaLLEl-RDP is a vendored snapshot. Preserve its notices and record local changes in `THIRD_PARTY.md`.
- Keep the graphics lock, preparation recipe, manifest validation and package checks consistent. After a recipe or lock change, run `python3 macOS/Dependencies/prepare.py` before building the app.
- `rdp_check_rdram` blocks the CPU on the GPU. Any change near it needs a before and after measurement and identical images.
- Use the synthetic fixtures and disposable directories. Keep traces, validation, timestamps and image readback out of timed runs. Leave global Metal shader validation off on affected systems.
- Run `python3 -B macOS/Tools/check.py graphics` in a logged-in desktop session before sharing a renderer change.
