# Cartello 1.0 for Apple silicon

**Requires macOS 27 or later on Apple silicon**

Cartello runs Nintendo 64 games you supply. The Mac app includes a resizable library, keyboard input, native gamepad profiles and the KosmicKrisp graphics driver. It includes no games or commercial box art.

Download **Cartello-macOS-arm64.zip** and its matching SHA-256 file below. [Verify the download](Release.md#install-and-recover), then drag Cartello to Applications. **Cartello-source.zip** includes both pinned submodules for building from source.

- Use **Cartello → Check for Updates…** to review a new release. Automatic checks run daily from the library and can be turned off in **Settings → Software Update**.
- Add files or a folder from the File menu. Cartello remembers read-only access. Use **Locate Game** if a file moves or its drive needs authorization.
- Existing players should [back up their data](README.md#library-and-saves) before upgrading. Use **File → Import Previous Data** for earlier installations. Existing saves and manual covers take precedence.
- In-game saves and states are replaced only after writing the new file. If a save is pending, leave the game open, restore disk space or permissions and choose **Game → Retry Failed Saves**.
- Cover downloads are optional and off by default. Enabling them sends requests based on cartridge code and region to GitHub. Custom covers and downloaded thumbnails work offline.
- Right-click a game and choose **Cheats…** for offline cheats and custom GameShark codes. Use **Pause → Cheats** while playing. Keep a clean backup of your saves.
- Use **⌘4** to configure controllers. Exposed controls vary by model, firmware and connection mode. Some devices lack separate C inputs or rumble.

## Known limits

Compatibility varies by game. An opening sequence or an automated input replay cannot establish that a game is playable to completion. Use unencrypted ZIP or 7Z archives with a single cartridge for predictable matching. Games with a shared product code may also share cover art. External volumes must be connected to play their games. Existing unsandboxed preferences or Transfer Pak paths may need to be selected or configured again.

See [installation and recovery](Release.md#install-and-recover) and [report a problem](https://github.com/PowerBeef/Cartello/issues/new/choose). Include your build number, macOS version, Mac model and a short reproduction. Keep ROMs, saves and identifying data private.
