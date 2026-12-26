# Version 1 format fixtures

These two small Zstandard ZIPs contain generated test data. No commercial software, user saves, personal paths or previous application is needed. They exercise the v1 schema in the paused CPU checkout before the core redesign. They do not establish that every historical revision used the same layout.

The input was `smoke.video_test(fill=True)` with 4 or 8 MiB in a marked temporary directory. The profile player saved after a DP fill. The fixture changes the repeated color words to `MUTATION` and stores an opaque progress sentinel. A fresh boot cannot reproduce either marker. The test verifies archive identity, loads into a disposable location twice and checks renderer bytes, battery data, progress and the restored framebuffer.

Keep these fixtures immutable. Add another reviewed case for a new layout. Never generate expected bytes as part of a verification run.
