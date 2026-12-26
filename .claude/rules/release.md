---
paths:
  - "macOS/Dependencies/**"
  - "macOS/Release.md"
  - "macOS/build.sh"
  - "macOS/Info.plist"
---

# Packaging and release tools

- Package the public app only with `python3 -B macOS/Dependencies/archive.py`. Internal and profile apps keep their own identifiers and output folders.
- `python3 -B macOS/Dependencies/release.py all` runs formatting, tests, both RustSec audits, native builds and synthetic graphics. Checks run on this Mac. There is no hosted CI.
- Follow `macOS/Release.md` for a release. Signing, draft creation and publication are separate operations, and each needs its own approval.
- Checks must never load credentials, scan a game folder or publish. `macOS/Tests/test_local_checks.py` enforces this.
