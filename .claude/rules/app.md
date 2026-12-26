---
paths:
  - "macOS/App/**"
  - "macOS/Shared/**"
  - "macOS/Player/**"
  - "macOS/Info.plist"
  - "data/macos/**"
  - "src/ui/apple.rs"
---

# SwiftUI app and player process

- Target Apple silicon and macOS 27 or later. SwiftUI is the only frontend. Cargo builds the arm64 library only.
- The library and the player are separate processes. The player owns the SDL window and polls GameController.
- Change `macOS/Player/Core.h` and `src/ui/apple.rs` together. Coordinate `CARTELLO_V1` messages and `CARTELLO_READY` across the producers, the Swift parser and the Python tools.
- App-scoped read access stays local. The player reads the short-lived resource bookmark from standard input before command bytes. The retry command is byte 8, and the Rust bridge handles it before SDL.
- Exercise access, relaunch and bookmark renewal with `python3 -B macOS/Tests/sandbox_access.py`. Check malformed files with `python3 -B macOS/Tests/invalid_inputs.py`.
- Keep legacy settings read-only. Preserve controller bit mappings.
- Build with `./macOS/build.sh`. Use `./macOS/build.sh swift` only with a matching public bundle, and `./macOS/build.sh internal swift` for the internal one. Rebuild fully after Rust, C++, bridge, dependency or build-script changes.
