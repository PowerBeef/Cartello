# Cartello releases

[Cartello **1.0**](https://github.com/PowerBeef/Cartello/releases/tag/v1.0.0) shipped as build 3 and uses version `1.0.0` in Cargo, the app bundle and the update feed. Match the reviewed commit to the `v1.0.0` tag. For each subsequent release, review the notes and increase both the version and the build number.

The public app targets Apple silicon and macOS 27 or later. Keep the only public renderer, KosmicKrisp, in the ZIP. A release draft remains private until a maintainer approves the actual downloaded bytes. Only a clean, reviewed tag can qualify for distribution.

## Install and recover

1. Download the Mac ZIP and its matching SHA-256 file from the [official releases](https://github.com/PowerBeef/Cartello/releases). In the download folder run `shasum -a 256 -c Cartello-macOS-arm64.zip.sha256`. A mismatch means stop and download the pair again.
2. Expand the ZIP, move the whole app to Applications and open it normally. If macOS refuses the signature, keep the old version and report the build number. Leave Gatekeeper enabled.
3. Before upgrading, quit both the player and library. Back up the entire [Cartello data folder](README.md#library-and-saves) elsewhere. Keep your game files and older build separately.
4. On the first sandboxed launch, use **File → Import Previous Data** for an older support folder. Add your games folder again to authorize it. If only one game has moved, right-click its entry and choose **Locate Game**. Reopen an existing save, create a state in a spare slot and relaunch before retiring the old folder.
5. If a save fails, keep the game open. Free space or restore write permission and choose **Game → Retry Failed Saves**. The player retries pending files on orderly shutdown. Closing it while a write is still failing discards that unsaved progress. A previous file remains intact if replacement failed. Force Stop can lose pending changes.
6. To roll back, quit Cartello, keep a copy of the current data and reinstall the previous trusted version. Restore a matching backup to a separate, empty folder with the app closed. Never overwrite the only copy. Library access may require selecting the original folder again.

## Local checks

Run the [release tool](Dependencies/release.py) from the checkout root. Cartello runs its checks on demand. The repository defines no hosted build, tag or scheduled workflows. There is no hosted daily audit or automatic issue creation. Check dependencies between releases with `audit`.

```sh
python3 -B macOS/Dependencies/release.py all
```

| Command in place of `all` | What it checks |
| --- | --- |
| `portable` | Rust formatting and the Python test suite. |
| `build` | Apple silicon core, public dependency tree, Swift syntax and types, both Clippy configurations, public Rust and Swift tests. |
| `toolchain` | Compare the Rust pin with the official stable manifest on demand. This replaces weekly version PRs. Review upgrades separately. |
| `audit` | Both Cargo lockfiles against one fresh [RustSec database](https://github.com/RustSec/advisory-db). Requires network access. |
| `native` | Portable tests, lane arithmetic, SPIR-V, both full and Swift-only builds, public archive, updater, sandbox, saves and synthetic graphics. Add `--no-graphics` to skip desktop tests. |
| `endurance` | Optional long pacing tests on the internal build following `native`. Runs separately from `all`. |
| `check` | Existing public app, driver inventory, binaries and symbol UUIDs. |
| `doctor` | Local settings, previous app, installed tools and Developer ID identity. It neither signs nor submits. |

Use the [Mac toolchain](README.md#build) and Python 3.14+. Install `cargo-audit` with `cargo install cargo-audit --locked` or keep a verified executable under `~/Library/Developer/Cartello Releases/Tools/bin/`. The native checks require the internal comparison driver, SPIR-V tools and Vulkan validation layers. Run graphics checks in a logged-in desktop session. Test data is synthetic. Local manifests and measurements stay in fresh `target/lab/native-*` folders. Keep private game tests separate.

## Release Mac setup

Use a trusted Apple silicon Mac for distribution. Review source before running it on this machine. Keep the release account, keys and private records off shared runners.

1. Install a Developer ID Application certificate and its private key in Keychain. Use `security find-identity -v -p codesigning` to confirm the selector. Configure an existing [App Store Connect CLI](https://asccli.sh) profile for Apple notarization or a [notarytool Keychain profile](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow) for that team. Install and authenticate the GitHub CLI for drafts.
2. Recover the original Sparkle key for `io.github.powerbeef.cartello.updates` on replacement hardware. Only when establishing the very first signing identity, run `python3 -B macOS/Dependencies/sparkle.py setup`. Compare the public key with `SUPublicEDKey` in the previous release. Keep encrypted backups of both private keys under the release owner’s control. Losing the Sparkle key can require a manual reinstall. See [Sparkle’s key guidance](https://sparkle-project.org/documentation/#eddsa-ed25519-signatures).
3. Keep these local defaults in `~/Library/Developer/Cartello Releases/config.json`, owned by the current user with mode `600`. Use an absolute reference path. Store selectors and the public key only. Never put passwords, tokens, private keys or credentials in the checkout, logs or chat.

```json
{
  "SIGN_IDENTITY": "<Developer ID certificate fingerprint>",
  "CARTELLO_ASC_PROFILE": "<existing profile name>",
  "CARTELLO_SPARKLE_PUBLIC_KEY": "<public key from the previous release>",
  "CARTELLO_PREVIOUS_APP": "/absolute/path/to/v1.0.0/3/Compatibility/Cartello.app"
}
```

For notarytool, replace `CARTELLO_ASC_PROFILE` with `CARTELLO_NOTARY_PROFILE`. Shell values take precedence. Only `doctor`, `qualify` and `distribute` load these defaults. Run `python3 -B macOS/Dependencies/release.py doctor` to check this machine. The Keychain and Apple service are verified during distribution.

The previous app is the archived **pre-signing** public build. The state fixture starts its player directly. The distributed player inherits its sandbox from the library and needs that parent at launch. Keep the reference private. For a real upgrade test, install the prior signed download on a separate Mac.

## Prepare a candidate

1. Increase the stable three-part version in Cargo.toml, Cargo.lock and the bundle template. Increase the numeric build for each candidate. Update the [plain-text notes](UpdateNotes.txt) before tagging. An equal or lower marketing version will not be offered.
2. Review both pinned submodules, the [accuracy baselines](Development.md#1-establish-accuracy-before-measuring-speed), notices and distribution rights. Keep cover downloads opt-in. Exclude games, saves, covers, private replays and credentials.
3. Use a clean, reviewed commit with a matching `vMAJOR.MINOR.PATCH` tag. Set `TAG` and `BUILD` to that tag and the new positive integer. Only run the release steps on trusted code.

```sh
python3 -B macOS/Dependencies/release.py qualify --tag "$TAG" --build "$BUILD"
```

Qualification runs all normal checks and the 4 MiB and 8 MiB cross-version save tests. Use `--previous /absolute/path/to/Cartello.app` to override the stored reference. The generated source ZIP includes pinned submodule contents and a revision manifest. Rebuild a clean extraction and compare public features and notices. GitHub’s automatic source archives omit submodule contents.

## Sign and verify

```sh
python3 -B macOS/Dependencies/release.py distribute --tag "$TAG" --build "$BUILD"
```

Distribution verifies the exact qualified app and source, refreshes both RustSec checks again and checks the update key. A refresh failure, vulnerability or changed lockfile blocks signing. Review warnings for the public tree and optional dependencies separately.

The Mac saves a private compatibility reference, signs nested libraries, the player and the library with their respective entitlements, then submits the ZIP to Apple. It checks the accepted log against the submitted bytes, staples the ticket, rebuilds the ZIP and verifies the extracted app with Gatekeeper. Sparkle signs the final ZIP and the bundle-specific feed. The public library embeds the arm64 updater and its [sandboxed installer](https://sparkle-project.org/documentation/sandboxing/). Internal builds omit the updater.

Keep `~/Library/Developer/Cartello Releases/<tag>/<build>/` private. Retain the qualification and audit records, notary logs, archive manifest, three matching dSYMs and the compatibility reference. A reused record directory blocks distribution. For a retry, qualify a fresh build number. Match crash UUIDs with `xcrun dwarfdump --uuid`. Redact game names, local paths, accounts and device IDs before sharing findings.

## Publish an update

Push the reviewed tag, then explicitly create an unpublished GitHub draft.

```sh
python3 -B macOS/Dependencies/release.py draft --tag "$TAG" --build "$BUILD"
```

The command checks the remote tag and uploads only the verified Mac ZIP, source ZIP, `appcast.xml` and their three SHA-256 files from the private `Distribution` folder. It downloads the draft and compares all six files with the signed release record. A failure leaves the draft unpublished.

Review the notes, test the downloaded bytes and approve publication separately. Marking a stable release **Latest** exposes the [signed update feed](https://github.com/PowerBeef/Cartello/releases/latest/download/appcast.xml). After verifying the public download, point `CARTELLO_PREVIOUS_APP` at that build’s private `Compatibility/Cartello.app` for the next release. Never replace an existing signed asset.

## Acceptance record

For every row record the tag, build, macOS version, Mac model, result and steps. An untested row stays open. Save the record privately.

| Area | Required evidence |
| --- | --- |
| Download | Recheck the three SHA-256 files against the downloaded draft. On a second Mac, verify the quarantined app with the commands below. Launch from Applications online and offline. |
| Software Update | Run `python3 -B macOS/Tests/updates.py` for signed discovery, a current version, an altered feed and a wrong-app feed. Check reminders, skip, cancellation, download, install and relaunch on a test Mac with a prior signed build. Verify no interruption during play and no replacement of portable saves. |
| Access and upgrades | Fresh account, previous Cartello and Gopher64 Metal data, broken permissions, disconnected and reconnected external disk, renamed games, folder imports, ZIP and 7Z, manual cover, favorites and profiles. Confirm no cover request before opt-in. |
| Saves | Run [save reliability](Tests/save_reliability.py) and [cross-version saves](Tests/save_compatibility.py). Check pending writes on pause and exit, rewind, fast save/load, all slots, EEPROM, SRAM, FlashRAM, Controller Paks and 4 MiB and 8 MiB interchange. Keep the opaque achievement payload byte-for-byte. Test a read-only destination. Use the [disposable disk image](Tests/volume_loss.py) for low space and disconnection during play. Record physical media tests separately. |
| Hardware | Early and recent Apple silicon, minimum and current macOS 27 updates, low memory, sleep/wake, unplugging an external display, fullscreen and audio device changes. |
| Controllers | Physical NSO N64, Xbox, PlayStation, Switch and 8BitDo devices where available. Check C and Z, rumble, reconnect, focus loss, duplicate pads, four ports, keyboard reservation and profile changes. Record devices individually. |
| Gameplay | Compare local, identical input replays for the Ocarina opening, Indiana Jones pauses, Quake II, StarCraft 64, World Driver Championship, PAL and Expansion Pak. Record stalls, audio starvation, CPU time and peak memory separately from image checks. Run the local `endurance` command for sustained synthetic tests. Never upload private replays. |
| Accessibility | Use only the keyboard, then VoiceOver. Check focus, game actions, favorites, settings and remapping, increased contrast, Reduce Motion, long titles and localized dates at Larger Text and More Space on short, tall and ultrawide screens. |

```sh
codesign --verify --deep --strict Cartello.app
xcrun stapler validate Cartello.app
spctl --assess --type execute --verbose=4 Cartello.app
```

## Release notes and withdrawal

Use the reviewed [release notes](ReleaseNotes.md) with the verified version, build, supported hardware, source link, checksum files and outstanding limitations. Keep the draft private if any release gate fails. If a published build risks save loss, stop distribution, warn users to preserve both copies, record the affected build and hashes, restore the previous verified download and issue a corrected version under a new tag. Never silently replace an existing asset.
