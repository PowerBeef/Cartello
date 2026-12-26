# Version 1 format fixtures

These two small Zstandard ZIPs contain generated test data. No commercial software, user saves, personal paths or previous application is needed. They exercise the v1 schema in the paused CPU checkout before the core redesign. They do not establish that every historical revision used the same layout.

The input was `smoke.video_test(fill=True)` with 4 or 8 MiB in a marked temporary directory. The profile player saved after a DP fill. The fixture changes the repeated color words to `MUTATION` and stores an opaque progress sentinel. A fresh boot cannot reproduce either marker. The test verifies archive identity, loads into a disposable location twice and checks renderer bytes, battery data, progress and the restored framebuffer.

Keep these fixtures immutable. Add another reviewed case for a new layout. Never generate expected bytes as part of a verification run.

## Cartello 1.0 mapped-memory states

`released-1.0-mapped-4.zip` and `released-1.0-mapped-8.zip` were written on 26 December 2026 by the signed Cartello 1.0 app (build 3) with `save_exchange.py --released APP --write-fixtures FOLDER`. The tool signs a temporary copy without the sandbox and leaves the app unchanged. The input was `smoke.mapped_test()`, a generated program that runs from a mapped page and copies a word between two mappings of one data page.

The tool then planted a source word and the opaque progress sentinel. The word reaches its copy only if the restored address translation still works, so the test proves that the guest continued rather than restarted. `save_exchange.py` runs the same check live in both directions.
