# Working on Cartello

The canonical repository is [PowerBeef/Cartello](https://github.com/PowerBeef/Cartello). Start with the [recursive clone instructions](README.md#build-on-mac) or update an existing checkout. Run the commands below from the repository root.

## Update an existing checkout

Check the current branch, local edits and remote before updating. If you have uncommitted work, save it on a branch before switching branches.

```sh
git status --short --branch
git remote -v
```

If `origin` still points to `PowerBeef/gopher64-metal`, update its URL once. Keep your own fork as `origin` if that is how you contribute.

```sh
git remote set-url origin https://github.com/PowerBeef/Cartello.git
```

For a clean checkout tracking Cartello directly, fast-forward `main` and initialize its pinned dependencies. If the fast-forward fails, inspect the local commits before reconciling them.

```sh
git switch main
git pull --ff-only
git submodule update --init --recursive
git submodule status --recursive
```

The two active submodules are `src/compat/sse2neon` and `retroachievements/rcheevos`. ParaLLEl-RDP and libadrenotools are [source snapshots](THIRD_PARTY.md#source-snapshots). A pre-Cartello checkout can still have nested Git metadata at those paths. If Git reports a conflict there, preserve any local changes and use a fresh recursive clone in a separate folder.

After moving a checkout, open the new folder in your editor. See the [Mac troubleshooting guide](macOS/README.md#troubleshooting) for cached compiler paths and moved ROMs.

## Where changes belong

| Area | Start here |
| --- | --- |
| SwiftUI library, settings, artwork and launch errors | [macOS/App](macOS/App) |
| Controller mapping, settings encoding and renderer selection | [macOS/Shared](macOS/Shared) |
| Player process and Swift-to-Rust interface | [macOS/Player](macOS/Player) and [src/ui/apple.rs](src/ui/apple.rs) |
| Emulated hardware, input and persistence | [src/device](src/device), [src/ui](src/ui) and [src/savestates.rs](src/savestates.rs) |
| Graphics initialization, memory use and shader preparation | [src/ui/video.rs](src/ui/video.rs), [parallel-rdp/interface.cpp](parallel-rdp/interface.cpp) and [build.rs](build.rs) |
| Mac dependency preparation and bundle checks | [macOS/Dependencies](macOS/Dependencies) |
| Portable interface and translations | [src/ui/gui](src/ui/gui) and [translation guide](data/translations/README.md) |
| App icons | [data/icon/generate.swift](data/icon/generate.swift) and [generator](data/icon/generate.sh) |

## Choose checks for the change

| Change | Suggested verification |
| --- | --- |
| Documentation | Check relative links, headings, paths and command examples. Run `git diff --check`. |
| Rust | Run `cargo fmt --all -- --check` and `cargo check --locked` for the portable frontend. Use the native build for Apple-specific code. |
| Swift | Run `xcrun swift-format lint --strict --recursive macOS` and rebuild the affected [Mac variant](macOS/README.md#build). |
| Native bridge or shared graphics code | Build the public and internal apps. Check the settings keys, driver IDs and player messages on both sides of the bridge. See [verification](macOS/README.md#verify) for separate runtime checks. |
| Packaging | Build the public app and follow [the archive instructions](macOS/README.md#package-the-public-app). Check the extracted bundle and the recorded SHA-256. |

The [build workflow](.github/workflows/build.yml) compiles the portable core on ordinary macOS pushes. Native Mac qualification is a [separate manual workflow](.github/workflows/native-macos.yml) for a trusted Apple silicon runner. Its graphics steps use synthetic fixtures and require an active desktop session. Performance comparisons and long gameplay sessions are optional, separate tasks.

## Share a change

Keep each pull request focused. Describe the behavior, affected platforms and checks performed. For graphics changes, distinguish frame comparisons from timing runs and include the build variant, hardware, resolution, VSync and cache state.

Keep local games in `roms/` or outside the checkout. Use `target/` for generated apps, ZIPs and local reports. Review `git diff --cached --stat` and `git diff --cached --check` before committing. Exclude game files, save data, credentials and personal paths from commits, issue reports and CI uploads.

Use the [issue tracker](https://github.com/PowerBeef/Cartello/issues/new/choose) for reproducible bugs. Include the game title, region, revision if known, and the shortest steps that show the problem. On Mac, **Game → Copy Graphics Details** collects renderer information without including the game path.
