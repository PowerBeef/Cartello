# First public release

Cartello **1.0** uses version `1.0.0` in Cargo, the app bundle and the update feed. Match the reviewed commit to the `v1.0.0` tag. For each subsequent release, review the notes and increase both the version and the build number.

The public app targets Apple silicon and macOS 27 or later. Keep the only public renderer, KosmicKrisp, in the ZIP. A release draft remains private until a maintainer approves the actual downloaded bytes. A green branch build alone does not qualify a release.

## Install and recover

1. Download the Mac ZIP and its matching SHA-256 file from the [official releases](https://github.com/PowerBeef/Cartello/releases). In the download folder run `shasum -a 256 -c Cartello-macOS-arm64.zip.sha256`. A mismatch means stop and download the pair again.
2. Expand the ZIP, move the whole app to Applications and open it normally. If macOS refuses the signature, keep the old version and report the build number. Leave Gatekeeper enabled.
3. Before upgrading, quit both the player and library. Back up the entire [Cartello data folder](README.md#library-and-saves) elsewhere. Keep your game files and older build separately.
4. On the first sandboxed launch, use **File → Import Previous Data** for an older support folder. Add your games folder again to authorize it. If only one game has moved, right-click its entry and choose **Locate Game**. Reopen an existing save, create a state in a spare slot and relaunch before retiring the old folder.
5. If a save fails, keep the game open. Free space or restore write permission and choose **Game → Retry Failed Saves**. The player retries pending files on orderly shutdown. Closing it while a write is still failing discards that unsaved progress. A previous file remains intact if replacement failed. Force Stop can lose pending changes.
6. To roll back, quit Cartello, keep a copy of the current data and reinstall the previous trusted version. Restore a matching backup to a separate, empty folder with the app closed. Never overwrite the only copy. Library access may require selecting the original folder again.

## Set up update signing on the release Mac

Use the same protected release Mac for Apple signing, notarization and update signing. These credentials have distinct jobs.

1. Install the **Developer ID Application** certificate with its private key in the release user’s Keychain. Confirm it with `security find-identity -v -p codesigning`. Configure a [notarytool Keychain profile](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow) for this Apple team.
2. On that Mac, run `python3 -B macOS/Dependencies/sparkle.py setup` once. The [pinned Sparkle tools](Dependencies/sparkle.py) create or retrieve the dedicated `io.github.powerbeef.cartello.updates` identity in the login Keychain. Approve the Keychain request on the release Mac. Only copy the printed **public** key value.
3. Set `CARTELLO_SPARKLE_PUBLIC_KEY` in the protected GitHub **release** environment as a variable. For local qualification export the same public value in your shell. The release build embeds it as `SUPublicEDKey`. Before distribution the tool compares that value with the release Mac’s Keychain identity. Missing or mismatched keys stop distribution.
4. Keep encrypted backups of both private keys under the release owner’s control. Keep credentials out of Git, runner logs, source archives and chat. With strict signed feeds and pre-extraction verification, losing the Sparkle key can require users to reinstall manually. Review [Sparkle’s key guidance](https://sparkle-project.org/documentation/#eddsa-ed25519-signatures) before a signing change.

The public library embeds the arm64 Sparkle framework with its installer XPC service. Outgoing networking already exists for covers. Only the library receives the two [sandbox installer lookups](https://sparkle-project.org/documentation/sandboxing/) for its own bundle ID. The game player keeps its existing inherited entitlements. Internal and profiling apps ship without Sparkle.

## Publish an update

- For updates after 1.0, increase the stable three-part version and the numeric build. Edit [the plain-text update notes](UpdateNotes.txt) before tagging. The client rejects a lower or equal marketing version, even when the build number increases.
- Run the qualification and distribution steps below. The workflow signs nested executables from the inside out, submits the ZIP for Apple notarization, staples the accepted ticket and re-creates the archive. It signs those **final ZIP bytes** and the bundle-specific `appcast.xml` with Sparkle. Release notes are embedded in the signed feed.
- In the GitHub draft, verify the Mac ZIP, source ZIP, `appcast.xml` and all three matching SHA-256 files. Test the old signed release on a separate Mac before general rollout. Keep the draft private until approval. Publishing a stable release as **Latest** exposes its [update feed](https://github.com/PowerBeef/Cartello/releases/latest/download/appcast.xml). Keep the versioned ZIP name and bytes unchanged. The first release establishes trust for subsequent upgrades.
- If a release needs to be withdrawn, redirect **Latest** to the previous known-good stable release and ship a corrected higher version. Never edit an already signed feed or ZIP in place. A version downgrade requires a manual reinstall with a verified backup.

## Prepare a candidate

Use a dedicated, trusted Apple silicon Mac with a graphical session and the [native build tools](README.md#build). Install the internal comparison driver, Vulkan validation layers and SPIR-V tools there. Keep the release keychain off pull request runners. Use a trusted prior public build outside the checkout. The first release can use the archived pre-release build that produced the compatibility fixtures.

- Review every change and pin both submodules. Choose the version in Cargo.toml and update Cargo.lock and the bundle template together. Use a matching `vMAJOR.MINOR.PATCH` tag on the reviewed commit. Increase the numeric build for every candidate. Tags and publication are explicit maintainer decisions.
- Run the portable checks, both Clippy configurations, both Cargo audits and the [accuracy baselines](Development.md#1-establish-accuracy-before-measuring-speed). Review advisories for the public tree and optional services separately. A maintainer should triage the scheduled security job and review repository alert settings.
- Confirm that the notices match the build. Verify the app icon and cheat catalog provenance and any artwork download terms with their licensors before distribution. Keep downloads opt-in. Never put game images, covers, saves, credentials or private replays into the release.
- For an untagged local build, `python3 -B macOS/Dependencies/release.py check` verifies the public app, inventory and symbol UUIDs. `python3 -B macOS/Tests/sandbox_access.py` launches a separate ad hoc test app four times. It checks denied access before restoration, file and folder grants before and after renames and renewal, two archive formats, the real player, read-only access and state reload. Set `CARTELLO_PROBE_IDENTITY` explicitly to a local signing identity to also exercise hardened library validation. The probe never contacts the notary service.
- On the clean tag, set `TAG`, `BUILD` and `PREVIOUS_APP` to the reviewed tag name, build number and absolute prior bundle path. Qualification runs the native and graphics tests, sandbox probe and cross-version saves. It prepares a committed source ZIP with the two submodule snapshots and revision manifest. Rebuild it from a clean extraction with `./macOS/build.sh` and compare public features and notices. A GitHub-generated repository ZIP omits submodule contents.

```sh
python3 -B macOS/Dependencies/release.py qualify --tag "$TAG" --build "$BUILD" --previous "$PREVIOUS_APP"
```

## Sign and verify

This step submits the public binary to Apple. Use the local Developer ID Application identity in `SIGN_IDENTITY` and choose exactly one notarization profile. Set `CARTELLO_NOTARY_PROFILE` for an existing notarytool Keychain profile, or `CARTELLO_ASC_PROFILE` for a local [App Store Connect CLI](https://asccli.sh) profile with access to the signing team’s [Notary API](https://developer.apple.com/documentation/notaryapi). Verify the latter with `asc --profile "$CARTELLO_ASC_PROFILE" notarization list --limit 1` before signing. The CLI path uses `asc notarization submit --wait` and `asc notarization log --fetch` (CLI version 7.22.0). Keep passwords and private keys out of the repository, workflow logs and command arguments. Review [Apple’s notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow).

```sh
python3 -B macOS/Dependencies/release.py distribute --tag "$TAG" --build "$BUILD"
```

The tool compares the tag, build, source and qualification evidence, signs nested libraries, records the new core fingerprint, signs the player and parent with separate entitlements, requires acceptance, retrieves the notary log and staples the app. It rebuilds the ZIP, verifies the extracted signature, ticket and Gatekeeper assessment and checks the final digest. A failed signing attempt requires a fresh qualification before redistributing changed bytes.

**Local release.** Without a configured release runner, a tag runs the ordinary hosted build checks. Qualify, sign and notarize on the release Mac using the steps above. Create a draft against the verified tag with only the six files listed above and use the same download checks before publication.

**GitHub automation.** Restrict `v*` tags and protect the `release` environment with required reviewers. Keep the private runner disconnected until this is configured. Route the [tag job](../.github/workflows/build.yml) with the repository variable `MACOS_RELEASE_RUNNER`. Set `CARTELLO_PREVIOUS_APP`, `CARTELLO_SPARKLE_PUBLIC_KEY` and `CARTELLO_NOTARY_PROFILE` as release environment variables and `APPLE_DEVELOPER_ID` as the identity selector secret. The signing key and notary profile stay in the runner’s Keychain. The workflow calculates the build number from the run number and attempt. An isolated Ubuntu job verifies all three checksums before creating a draft. No workflow publishes a final release. Follow [GitHub’s guidance on trusted runners](https://docs.github.com/en/actions/reference/security/secure-use).

Distribution saves the private qualification JSON, both notary files, the archive JSON and three matching dSYMs under `~/Library/Developer/Cartello Releases/<tag>/<build>/`. Retain test logs with them. A reused record directory blocks distribution. Use a fresh build number for retries. Match a crash report’s binary UUID against `target/Symbols/<UUID>.dSYM` using `xcrun dwarfdump --uuid`. Before sharing diagnostics, strip game names, local paths, device IDs and accounts. Use [issues](https://github.com/PowerBeef/Cartello/issues/new/choose) for reproducible problems and privacy questions. Never attach game files, private save files or an unredacted report.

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
| Gameplay | Compare local, identical input replays for the Ocarina opening, Indiana Jones pauses, Quake II, StarCraft 64, World Driver Championship, PAL and Expansion Pak. Record stalls, audio starvation, CPU time and peak memory separately from image checks. Run the manual native workflow with endurance enabled for the sustained synthetic test. Never upload private replays. |
| Accessibility | Use only the keyboard, then VoiceOver. Check focus, game actions, favorites, settings and remapping, increased contrast, Reduce Motion, long titles and localized dates at Larger Text and More Space on short, tall and ultrawide screens. |

```sh
codesign --verify --deep --strict Cartello.app
xcrun stapler validate Cartello.app
spctl --assess --type execute --verbose=4 Cartello.app
```

## Release notes and withdrawal

Use the reviewed [release notes](ReleaseNotes.md) with the verified version, build, supported hardware, source link, checksum files and outstanding limitations. Keep the draft private if any release gate fails. If a published build risks save loss, stop distribution, warn users to preserve both copies, record the affected build and hashes, restore the previous verified download and issue a corrected version under a new tag. Never silently replace an existing asset.
