---
name: cartello-check
description: Choose and run the right Cartello checks for a change. Use after editing Rust, C++, Swift, Python or build files, before committing, and when asked whether a change is safe or tests pass.
---

Run from the checkout root.

1. Run `python3 -B macOS/Tools/check.py`. It picks lanes from the files not yet pushed to `main`, runs them in parallel and prints one line per lane. Use `--list` to see the choice first.
2. If a lane fails, read its log in `target/checks/`. Fix the first real error, then rerun. Never weaken a test, a baseline or a lint rule to get a pass.
3. Read the `Not run, needed for these changes` lines. They appear for every tier and name checks that need a built app, a desktop or the network. Run them when the change reaches that behavior, or report them as not run.

| Tier | Use it for |
| --- | --- |
| `fast` | Documentation, Python and any quick loop |
| `core` | Rust, C++, Cargo and bridge changes |
| `app` | SwiftUI library, shared Swift and player changes |
| `graphics` | Renderer, driver or packaging changes. Opens windows and takes far longer |
| `release` | Before a release. Adds the RustSec audits |

The unit tests do not build the app. After Rust, C++, bridge or dependency changes, run `./macOS/build.sh` before any runtime check. For Swift-only changes with a matching public bundle, `./macOS/build.sh swift` is enough.

Report what passed, what failed and what was not run. A passing `core` tier says nothing about speed. For changes to `src/device`, `parallel-rdp` or audio and video, follow with `cartello-perf`.
