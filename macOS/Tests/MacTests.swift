import AppKit
import Foundation
import GameController

@main
enum Tests {
  // Graphical tests may run from inside a copy of the app. A test assertion
  // must report a nonzero exit, never an OS crash dialog bearing the app name.
  private static func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("Test failed: \(message)\n".utf8))
    exit(1)
  }

  private static func check(_ condition: Bool, line: Int = #line) {
    if !condition { fail("MacTests.swift line \(line)") }
  }

  @MainActor static func main() async {
    do { try await runTests() } catch { fail(error.localizedDescription) }
  }

  @MainActor static func runTests() async throws {
    if CommandLine.arguments.count == 2 {
      try await exerciseSession(URL(filePath: CommandLine.arguments[1]))
      return
    }
    try await accessTests()
    try await coverTests()
    try cheatTests()
    try updateTests()
    windowTests()
    libraryLayoutTests()
    pauseLayoutTests()
    rendererTests()
    try pauseTests()
    try mappingTests()
    try controllerTests()
    let controller = GCController.withExtendedGamepad()
    let snapshot = controller.extendedGamepad!
    snapshot.buttonA.setValue(1)
    snapshot.leftTrigger.setValue(1)
    snapshot.dpad.setValueForXAxis(0, yAxis: 1)
    snapshot.leftThumbstick.xAxis.setValue(1)
    var layout = PadLayout()
    check(PadMapper(layout, source: PadSource(extended: snapshot)).read() == 0x0055_00a8)
    layout.swapAB()
    check(PadMapper(layout, source: PadSource(extended: snapshot)).read() == 0x0055_0068)

    var pad = PadState()
    pad.x = 0.07
    pad.y = 0.02
    check(pad.packed(deadzone: 10) == 0)
    pad.x = -1
    pad.y = 0
    pad.buttons = 0x0880
    check(pad.packed(deadzone: 10) == 0x00ab_0880)
    pad.x = 1
    pad.y = -1
    pad.buttons = 0x0a80
    check(pad.packed(deadzone: 10) == 0xba46_0a80)
    pad.x = 0
    pad.y = 1
    pad.buttons = 0x0080
    check(pad.packed(deadzone: 10) == 0x5500_0080)

    let ports = assignedPorts([nil, 2, 3, nil], available: [2, 3, 4], first: 0)
    check(ports == [4, 2, 3, nil])
    check(assignedPorts(ports, available: [3, 4], first: 1) == [nil, 4, 3, nil])
    check(assignedPorts(ports, available: [], first: 0) == [nil, nil, nil, nil])
    var settings = PlaySettings()
    check(settings.fullscreen && settings.forPlayer().fullscreen)
    settings.fullscreen = false
    settings.integerScaling = true
    let data = try JSONEncoder().encode(settings)
    let wire = try JSONSerialization.jsonObject(with: data) as? [String: Any]
    check(wire?["integer_scaling"] as? Bool == true && wire?["integerScaling"] == nil)
    check(wire?["renderer"] == nil)
    check(wire?["fullscreen"] as? Bool == false)
    let decoded = try JSONDecoder().decode(PlaySettings.self, from: data)
    check(settings == decoded && !decoded.forPlayer().fullscreen)
    settings.resetGameplayAndDisplay()
    check(settings.fullscreen)

    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    let nested = root.appending(path: "Test Files")
    try FileManager.default.createDirectory(at: nested, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let file = nested.appending(path: "Test Game.Z64")
    try (Data([0x80, 0x37, 0x12, 0x40]) + Data(count: 4092)).write(to: file)
    try Data([0, 0, 0, 0]).write(to: root.appending(path: "Ignore.bin"))
    try Data().write(to: root.appending(path: "Ignore.txt"))
    let store = root.appending(path: "Library.json")
    let library = Library(store: store)
    try Data("broken".utf8).write(to: root.appending(path: "broken.zip"))
    try Data([0x80, 0x37, 0x12, 0x40]).write(to: root.appending(path: "tiny.z64"))
    library.add([root])
    library.cancelImports()
    while library.importing { try await Task.sleep(for: .milliseconds(10)) }
    check(library.games.isEmpty && library.error == nil)
    library.add([root, file])
    while library.importing { try await Task.sleep(for: .milliseconds(10)) }
    check(library.games.count == 1)
    let game = library.games[0]
    check(game.name == "Test Game")
    library.section = .recent
    check(library.results.isEmpty)
    library.section = .favorites
    library.favorite(game)
    check(library.results.count == 1)
    let restored = Library(store: store)
    check(restored.games.first?.favorite == true)
    restored.query = "unmatched"
    check(restored.results.isEmpty)
    restored.remove(game)
    check(FileManager.default.fileExists(atPath: file.path))
    check(Library(store: store).games.isEmpty)
    print("Passed gamepad mappings, stick calibration, hot-plug, settings and library tests.")
  }

  @MainActor static func accessTests() async throws {
    let fm = FileManager.default
    let root = fm.temporaryDirectory.appending(path: UUID().uuidString).resolvingSymlinksInPath()
    let old = root.appending(path: "Gopher64 Metal")
    let now = root.appending(path: "Cartello")
    let original = old.appending(path: "saves")
    try fm.createDirectory(at: original, withIntermediateDirectories: true)
    defer { try? fm.removeItem(at: root) }
    let previous = old.appending(path: "Library.json")
    let store = now.appending(path: "Library.json")
    let rom = old.appending(path: "Original.Z64")
    let moved = old.appending(path: "Moved.Z64")
    let bytes = Data([0x80, 0x37, 0x12, 0x40]) + Data(count: 4092)
    try bytes.write(to: rom)
    try bytes.write(to: original.appending(path: "Fixture.mpk"))
    try bytes.write(to: original.appending(path: "Ignore.exe"))
    try fm.createSymbolicLink(at: original.appending(path: "Link.eep"), withDestinationURL: rom)
    let game = Game(url: rom, favorite: true, lastPlayed: Date(timeIntervalSince1970: 100))
    try JSONEncoder().encode([game]).write(to: previous)
    let result = try PreviousData.importFiles(from: old, into: now)
    check(result.games == [game] && result.count == 1)
    let pak = now.appending(path: "saves/Fixture.mpk")
    try Data([7]).write(to: pak)
    let second = try PreviousData.importFiles(from: old, into: now)
    check(second.count == 0)
    check(try Data(contentsOf: pak) == Data([7]))
    check(try Data(contentsOf: original.appending(path: "Fixture.mpk")) == bytes)
    try fm.copyItem(at: previous, to: store)
    let library = Library(store: store)
    try fm.moveItem(at: rom, to: moved)
    try library.relink(game, to: moved)
    let restored = Library(store: store)
    check(restored.games.first?.url == moved)
    check(
      restored.games.first?.favorite == true && restored.games.first?.lastPlayed == game.lastPlayed)
    let message = try GameResource.transfer(moved)
    let pipe = Pipe()
    try pipe.fileHandleForWriting.write(contentsOf: message + Data([GameCommand.save.rawValue]))
    try pipe.fileHandleForWriting.close()
    let received = try GameResource.receive(
      path: moved.path, length: String(message.count), input: pipe.fileHandleForReading)
    check(try Data(contentsOf: received) == bytes)
    check(try pipe.fileHandleForReading.readToEnd() == Data([GameCommand.save.rawValue]))
    check(
      (try? GameResource.receive(
        path: moved.path, length: "65537", input: pipe.fileHandleForReading)) == nil)
    try bytes.write(to: store)
    let invalid = Library(store: store)
    check(invalid.error != nil)
    invalid.add([moved])
    check(try Data(contentsOf: store) == bytes)
    var progress = LaunchProgress(requested: .primary)
    progress.receive("CARTELLO_V1 SAVE pending")
    check(progress.pendingSaves)
    progress.receive("CARTELLO_V1 SAVE recovered")
    check(!progress.pendingSaves)
    progress.receive("CARTELLO_V1 SAVE failed")
    check(progress.saveFailure)
    print("Passed migration, non-replacement, relinking, pipe framing and save status tests.")
  }

  @MainActor static func cheatTests() throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let identifier = "001A3BD0-AFB3DE1A-C:46"
    let filename = "001A3BD0-AFB3DE1A-C46.json"
    let legacy = root.appending(path: "cheats.json")
    let previous = Data(#"{"cheats":{"001A3BD0-AFB3DE1A-C:46":{"Health":null}}}"#.utf8)
    try previous.write(to: legacy)
    let fixture =
      #"{"Health":{"data":["80000000 0001"],"note":""},"Lives":{"data":["80000002 00??"],"note":"Pick lives","options":{"3":"03","99":"63"}}}"#
    try Data(fixture.utf8).write(to: root.appending(path: filename))
    func load() throws -> CheatBook {
      try CheatBook(identifier: identifier, config: root, resources: root)
    }
    var book = try load()
    let trigger = CheatEntry(
      id: "Press F9\\Trigger", note: "Press F9", data: ["88000001 0001"], options: nil)
    check(trigger.label == "Press ⌘G › Trigger" && !trigger.instructions.contains("F9"))
    let health = book.entries[0]
    let lives = book.entries[1]
    check(book.count == 1 && book.enabled(health))
    book.select(lives, on: true, option: "wrong")
    check(book.count == 1)
    book.select(lives, on: true, option: "99")
    try book.save()
    check(try load().option(lives) == "99")
    check(try load().enabled(health))
    book.disableAll()
    try book.save()
    check(try load().count == 0)
    check(try Data(contentsOf: legacy) == previous)
    for code in [
      "ZZ000000 1111", "80FFFFFF 1234", "81000000 1234\nD0000000 0000", "50000101 0001",
      "50000201 0001\n817ffffe 1111", "80000000 +FFF",
    ] {
      check((try? CheatBook.codes(code)) == nil)
    }
    try book.saveCustom(name: "Trigger", text: "88000002 00ff")
    check(book.count == 0)
    book.select(book.entries[0], on: true)
    check(book.hasButton)
    try book.saveCustom(name: "Action", text: "88000002 00fe", replacing: book.entries[0])
    try book.save()
    check(try load().hasButton && book.count == 1)
    book.remove(book.entries[0])
    check(book.count == 0 && book.profile.custom.isEmpty)
    try book.save()
    let menu = PauseMenu(title: "Fixture", rumble: false, cheatLoader: { try load() })
    menu.activate(.cheats)
    menu.handle(.select)
    check(menu.book?.enabled(health) == true && menu.pending == .reloadCheats)
    menu.handle(.down)
    menu.handle(.select)
    check(menu.page == .variants(1) && menu.focus == .option(0))
    menu.handle(.down)
    menu.handle(.select)
    check(menu.page == .cheats && menu.focus == .cheat(1))
    check(try load().option(lives) == "3")
    menu.activate(.disableCheats)
    check(try load().count == 0)
    menu.handle(.back)
    check(menu.page == .main && menu.focus == .cheats)
    for index in 0...7 { try book.saveCustom(name: "Example \(index)", text: "80000000 0001") }
    try book.save()
    menu.activate(.cheats)
    menu.handle(.right)
    check(menu.cheatPage == 1 && menu.focus == .cheat(5))
    menu.handle(.left)
    check(menu.cheatPage == 0 && menu.focus == .cheat(0))
    check(
      try CheatBook(identifier: "001A3BD0-AFB3DE1A-C:45", config: root, resources: root).entries
        .isEmpty)
    check((try? CheatBook(identifier: "../", config: root, resources: root)) == nil)
    let override = root.appending(path: "Cheats").appending(path: filename)
    try Data("broken".utf8).write(to: override)
    check((try? load()) == nil)
    check(try Data(contentsOf: override) == Data("broken".utf8))
    print(
      "Passed offline cheat matching, options, custom codes, pause navigation and legacy overrides."
    )
  }

  static func coverTests() async throws {
    func header(_ code: String, swap: Int = 0) -> Data {
      var raw = [UInt8](repeating: 0, count: 4096)
      raw.replaceSubrange(0..<4, with: [0x80, 0x37, 0x12, 0x40])
      raw.replaceSubrange(0x10...0x17, with: [0x00, 0x1A, 0x3B, 0xD0, 0xAF, 0xB3, 0xDE, 0x1A])
      raw.replaceSubrange(0x3b...0x3e, with: code.utf8)
      return Data(raw.indices.map { raw[$0 ^ swap] })
    }

    let index = try FlashcartCatalog(contentsOf: URL(filePath: "macOS/Covers/FrontCovers.json"))
    guard let front = index.front(for: "CZLE") else { fail("Missing regional front") }
    check(front.remote.host == "raw.githubusercontent.com")
    check(front.remote.path.hasPrefix("/n64-tools/n64-flashcart-menu-metadata/"))
    check(front.remote.path.hasSuffix("/metadata/C/Z/L/E/boxart_front.png"))
    check(index.front(for: "NSMP")?.code == "NSMP")
    check(index.front(for: "NFXE")?.code == "NFXE")
    check(
      index.front(for: "NFXP")?.remote.path.hasSuffix("/metadata/N/F/X/boxart_front.png") == true)
    check(index.front(for: "XXXX") == nil && index.front(for: "NFX/") == nil)
    for mask in [0, 1, 3] { check(CartridgeHeader.code(in: header("CZLE", swap: mask)) == "CZLE") }
    check(CartridgeHeader.code(in: header("CZLE").prefix(63)) == nil)
    check(CartridgeHeader.code(in: Data(repeating: 0, count: 64)) == nil)

    let fm = FileManager.default
    let root = fm.temporaryDirectory.appending(path: UUID().uuidString)
    try fm.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? fm.removeItem(at: root) }
    let game = root.appending(path: "Renamed Game.N64")
    let copy = root.appending(path: "A copy.V64")
    let unknown = root.appending(path: "CZLE.bin")
    try header("CZLE").write(to: game)
    try header("CZLE", swap: 1).write(to: copy)
    try header("XXXX").write(to: unknown)
    let expected = CartridgeHeader.read(game)
    check(expected != nil && CartridgeHeader.read(copy) == expected)
    let littleEndian = root.appending(path: "Reversed.n64")
    try header("CZLE", swap: 3).write(to: littleEndian)
    check(CartridgeHeader.read(littleEndian) == expected)
    for file in [game, copy, littleEndian] {
      check(CartridgeHeader.cheatID(for: file) == "001A3BD0-AFB3DE1A-C:45")
    }
    try Data("Read me".utf8).write(to: root.appending(path: "Info.txt"))
    for ext in ["zip", "7z"] {
      let archive = root.appending(path: "Multiple files." + ext)
      let tar = Process()
      tar.executableURL = URL(filePath: "/usr/bin/tar")
      tar.arguments = [
        "--format", ext == "7z" ? "7zip" : "zip", "-cf", archive.path, "-C", root.path, "Info.txt",
        game.lastPathComponent, unknown.lastPathComponent,
      ]
      try tar.run()
      tar.waitUntilExit()
      check(tar.terminationStatus == 0)
      check(CartridgeHeader.read(archive) == expected)
      check(CartridgeHeader.cheatID(for: archive) == "001A3BD0-AFB3DE1A-C:45")
    }

    let custom = root.appending(path: "Choices")
    let cache = root.appending(path: "Cache")
    let png = try Data(contentsOf: URL(filePath: "data/icon/cartello_256x256.png"))

    let offline = CoverArt(custom: custom, cache: cache, index: index) { _ in
      throw URLError(.notConnectedToInternet)
    }
    let store = CoverArt(custom: custom, cache: cache, index: index) { url in
      check(url == front.remote)
      return png
    }
    // A matching filename or a nearby image cannot turn an unknown cartridge into a match.
    let beside = unknown.deletingPathExtension().appendingPathExtension("png")
    try png.write(to: beside)
    check(try await offline.fetch(unknown).isEmpty)
    check(await store.thumbnail(for: unknown) == nil)
    check(await store.thumbnail(for: copy) == nil)
    check(Set(try await store.fetch(game)) == [game, copy])
    check(try await offline.fetch(copy).isEmpty)
    check(await offline.thumbnail(for: copy)?.source == .flashcart(front))
    let choice = root.appending(path: "Favorite.png")
    try png.write(to: choice)
    try await store.choose(choice, for: game)
    let moved = root.appending(path: "Relocated.z64")
    try CoverArt.preserveCustom(from: game, to: moved, in: custom)
    check(await offline.thumbnail(for: moved)?.source == .custom)
    check(await offline.thumbnail(for: game)?.source == .custom)
    try fm.removeItem(at: choice)
    do {
      try await store.choose(unknown, for: game)
      fail("Invalid custom image accepted")
    } catch is CocoaError {}
    // The migration must touch only old cache entries and be safe to repeat.
    let legacy = [
      "box-NUS-CZLE-USA.png", "label-NUS-NSME-USA.png", "Flashcart/CZLE.png",
      "Collections/example/Cover.png", "Libretro/Game.png", "Fingerprints/example.json",
    ]
    for name in legacy {
      let url = cache.appending(path: name)
      try fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
      try png.write(to: url)
    }
    let unrelated = cache.appending(path: "keep.png")
    try png.write(to: unrelated)
    await store.clearPreviousDownloads()
    await store.clearPreviousDownloads()
    for name in legacy { check(!fm.fileExists(atPath: cache.appending(path: name).path)) }
    check(try Data(contentsOf: unrelated) == png)
    check(try Data(contentsOf: beside) == png)
    check(await offline.thumbnail(for: game)?.source == .custom)
    check(await offline.thumbnail(for: copy)?.source == .flashcart(front))
    try await offline.reset(game)
    check(await store.thumbnail(for: game)?.source == .flashcart(front))
    try await store.choose(beside, for: unknown)
    check(await offline.thumbnail(for: unknown)?.source == .custom)
    try await offline.reset(unknown)
    check(await store.thumbnail(for: unknown) == nil)
    // A late response must leave a newly chosen cover in place.
    let race = CoverArt(custom: custom, cache: root.appending(path: "Empty"), index: index) { _ in
      try png.write(to: choice)
      try await store.choose(choice, for: game)
      return png
    }
    check(try await race.fetch(game) == [game])
    check(await race.thumbnail(for: game)?.source == .custom)
    check(try Data(contentsOf: game) == header("CZLE"))
    let broken = CoverArt(custom: custom, cache: root.appending(path: "Invalid"), index: index) {
      _ in
      Data("Not an image".utf8)
    }
    check(try await broken.fetch(game).isEmpty)
    do {
      _ = try await broken.fetch(copy)
      fail("Invalid downloaded image accepted")
    } catch is CocoaError {}
    check(await broken.thumbnail(for: copy) == nil)
    check(try await broken.fetch(copy).isEmpty)

    // Replacing the cartridge at the same path cannot reuse its old match.
    var replacement = header("XXXX")
    replacement.append(Data(repeating: 0, count: 4))
    try replacement.write(to: copy, options: .atomic)
    check(await store.thumbnail(for: copy) == nil)
    check(try await store.fetch(copy).isEmpty)
    print(
      "Passed n64-tools covers, cartridge headers, archives, cache migration and manual overrides.")
  }

  static func windowTests() {
    // Desktop coordinates can be negative. Titles and toolbars are outside the game content.
    let frame = CGRect(x: 140, y: 60, width: 1024, height: 608)
    let content = CGSize(width: 1024, height: 576)
    for visible in [
      CGRect(x: 0, y: 0, width: 1280, height: 690),
      CGRect(x: -600, y: 48, width: 600, height: 970),
      CGRect(x: 0, y: -430, width: 1280, height: 430),
      CGRect(x: 1910, y: 80, width: 800, height: 520),
      CGRect(x: 0, y: 0, width: 3440, height: 1376),
    ] {
      let resized = WindowFit.fittedFrame(
        frame, content: content, visible: visible, preserveAspect: false)
      check(visible.contains(resized))
      check(resized.width == min(frame.width, visible.width))
      check(resized.height == min(frame.height, visible.height))
      let player = WindowFit.fittedFrame(
        frame, content: content, visible: visible, preserveAspect: true)
      check(visible.contains(player))
      check(abs(player.width * 9 / 16 - (player.height - 32)) < 1)
      if visible.contains(frame) { check(player == frame && resized == frame) }
      check(
        WindowFit.fittedFrame(
          player, content: CGSize(width: player.width, height: player.height - 32),
          visible: visible, preserveAspect: true) == player)
    }
    let ntsc = WindowFit.fittedFrame(
      CGRect(x: 140, y: 60, width: 640, height: 512),
      content: CGSize(width: 640, height: 480),
      visible: CGRect(x: 0, y: 0, width: 1280, height: 392), preserveAspect: true)
    check(ntsc.size == CGSize(width: 480, height: 392))
    print("Passed scaled, portrait, short and ultrawide window checks.")
  }

  static func libraryLayoutTests() {
    // Sweep through column boundaries, including fractional widths on a Retina display.
    for width in stride(from: CGFloat(300), through: 5120, by: 0.5) {
      let pane = CGSize(width: width, height: 640)
      var lastTile: CGFloat = 0
      var lastThumbnail: CGFloat = 0
      for size in [LibraryItemSize.small, .medium, .large, .extraLarge] {
        let grid = LibraryLayout(viewport: pane, size: size, list: false)
        let list = LibraryLayout(viewport: pane, size: size, list: true)
        check(grid.columns >= 1 && list.columns == 1)
        check(grid.maxWidth + 2 * grid.inset <= width + 0.001)
        let gutters = CGFloat(grid.columns - 1) * grid.gap
        let tile = (grid.maxWidth - gutters) / CGFloat(grid.columns)
        check(tile > lastTile && list.thumbnailWidth > lastThumbnail)
        check(list.thumbnailWidth + 2 * list.inset + 150 < width)
        lastTile = tile
        lastThumbnail = list.thumbnailWidth
      }
    }

    func automatic(_ width: CGFloat, _ height: CGFloat, list: Bool = false) -> LibraryLayout {
      LibraryLayout(viewport: CGSize(width: width, height: height), size: .automatic, list: list)
    }
    check(automatic(0, 0).columns == 1)
    check(automatic(300, 260).columns == 2)
    check(automatic(400, 1200).columns == 2)
    let desktop = automatic(1440, 900)
    check(desktop.scale > automatic(800, 600).scale)
    check(automatic(1440, 320).columns > desktop.columns)
    check(automatic(3440, 1440).columns > desktop.columns)
    check(
      automatic(1440, 320, list: true).thumbnailWidth
        < automatic(1440, 900, list: true).thumbnailWidth)
    check(
      automatic(5120, 2880, list: true).thumbnailWidth
        == automatic(3440, 1440, list: true).thumbnailWidth)
    print("Passed automatic and manual library sizing checks for grid and list.")
  }

  @MainActor static func updateTests() throws {
    let now = Date()
    check(UpdatePolicy.delay(since: nil, now: now, failed: false) == 0)
    check(UpdatePolicy.delay(since: now, now: now, failed: false) == 86400)
    check(UpdatePolicy.delay(since: now, now: now, failed: true) == 3600)
    check(UpdatePolicy.delay(since: now.addingTimeInterval(60), now: now, failed: false) == 0)
    check(UpdatePolicy.displayVersion("1.0.0") == "1.0")
    check(UpdatePolicy.displayVersion("1.0.1") == "1.0.1")
    check(UpdatePolicy.displayVersion("1.0") == "1.0")
    check(UpdatePolicy.newer("1.10.0", than: "1.9.9"))
    for value in ["1.9.9", "1.9.0", "1.10", "v2.0.0", "2.1.0-beta", "2.-1.0", "02.0.0", "2.3.4/"] {
      check(!UpdatePolicy.newer(value, than: "1.9.9"))
    }
    let expected =
      "https://github.com/PowerBeef/Cartello/releases/download/v1.0.1/Cartello-macOS-arm64.zip"
    check(UpdatePolicy.accepts(URL(string: expected), version: "1.0.1", current: "1.0.0"))
    for other in [
      expected + "?mirror", expected.replacing("PowerBeef", with: "other"),
      expected.replacing("arm64", with: "internal"), expected.replacing("https", with: "http"),
    ] {
      check(!UpdatePolicy.accepts(URL(string: other), version: "1.0.1", current: "1.0.0"))
    }
    let metadata =
      #"{"tag_name":"v1.0.1","prerelease":false,"draft":false,"assets":[{"name":"Cartello-macOS-arm64.zip"}]}"#
    func parse(_ value: String, _ code: Int = 200) throws -> String? {
      try UpdatePolicy.publicRelease(Data(value.utf8), status: code, current: "1.0.0")
    }
    check(try parse(metadata) == "1.0.1")
    check(try parse(metadata.replacing("v1.0.1", with: "v1.0.0")) == nil)
    check(try parse("", 404) == nil)
    for field in ["prerelease", "draft"] {
      check(try parse(metadata.replacing("\"\(field)\":false", with: "\"\(field)\":true")) == nil)
    }
    check(try parse(metadata.replacing("arm64", with: "source")) == nil)
    do {
      _ = try parse(metadata, 403)
      fail("Rejected request was treated as a release")
    } catch is URLError {}
    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let library = Library(store: root.appending(path: "Library.json"))
    check(library.canUpdate)
    library.reviewingUpdate = true
    check(!library.canUpdate)
    library.add([root], play: true)
    check(!library.importing && library.playing == nil)
    library.reviewingUpdate = false
    library.error = "Pending save"
    check(!library.canUpdate)
    print("Passed stable release, update timing, source, origin and library interlock checks.")
  }

  static func pauseLayoutTests() {
    func layout(_ width: CGFloat, _ height: CGFloat) -> PauseLayout {
      PauseLayout(viewport: CGSize(width: width, height: height))
    }

    // Include transient zero sizes, fractional points and both sides of the
    // compact and side-by-side layout transitions during a live resize.
    for height: CGFloat in [0, 160, 240, 280, 353.5, 354, 390, 410.5, 411, 720, 1440, 2880] {
      for width in stride(from: CGFloat(0), through: 1024, by: 0.5) {
        let menu = layout(width, height)
        check((0...width).contains(menu.width) && (0...height).contains(menu.maxHeight))
        check(menu.inset >= 0 && 2 * menu.inset <= menu.width)
        check(menu.rowHeight >= 34 && menu.textScale >= 0.92)
        check(menu.radius >= 0 && menu.radius * 2 <= min(menu.width, menu.maxHeight))
      }
    }
    check(!layout(320, 240).sidebar && layout(640, 300).sidebar)
    check(!layout(384, 960).sidebar && !layout(640, 480).sidebar)
    check(layout(640, 480).width < layout(1280, 720).width)
    check(layout(1280, 720) == layout(3440, 720))
    check(layout(2560, 1440).width == layout(5120, 2880).width)

    let viewport = CGSize(width: 1440, height: 900)
    let list = LibraryLayout(viewport: viewport, size: .automatic, list: true)
    let menu = PauseLayout(viewport: viewport)
    check(menu.scale == list.scale && menu.textScale == list.textScale)
    print("Passed pause menu sizing and library scaling checks.")
  }

  @MainActor static func pauseTests() throws {
    var pad = MenuPad()
    let select = PadAction.shortcuts.mask
    check(pad.sample(select, menu: false, now: 1) == nil)
    check(pad.sample(0, menu: false, now: 1.1) == .toggle)
    check(pad.sample(0, menu: true, now: 1.2) == nil)
    // Gameplay may see an entire chord between two VI polls.
    for action in [PadAction.l, .r, .z, .b, .cLeft, .start] {
      _ = pad.gameplay(select)
      check(pad.gameplay(select | action.mask) == select | action.mask)
      _ = pad.gameplay(select)
      check(pad.sample(0, menu: false, now: 2) == nil)
    }
    let down = PadAction.dDown.mask
    check(pad.sample(down, menu: true, now: 3) == .down)
    check(pad.sample(down, menu: true, now: 3.1) == nil)
    check(pad.sample(down, menu: true, now: 3.4) == .down)
    check(pad.sample(0x5500_0000, menu: true, now: 4) == .up)
    check(pad.sample(0x00ab_0000, menu: true, now: 4.1) == .left)
    check(pad.sample(PadAction.b.mask, menu: true, now: 5) == .back)
    check(pad.sample(PadAction.a.mask, menu: true, now: 6) == .select)
    check(pad.sample(PadAction.a.mask, menu: true, now: 7) == nil)
    pad.reset(holding: PadAction.a.mask)
    check(pad.gameplay(PadAction.a.mask) == 0)
    check(pad.gameplay(0) == 0 && pad.gameplay(PadAction.a.mask) == PadAction.a.mask)

    let menu = PauseMenu(title: "Test", rumble: true)
    check(menu.focus == .resume && !menu.items.contains(.load))
    menu.activate(.load)
    check(menu.pending == nil)
    menu.handle(.down)
    menu.handle(.left)
    check(menu.pending == .previousSlot)
    menu.pending = nil
    menu.updateSlot(9, modified: 0, result: 0)
    menu.activate(.save)
    check(menu.pending == .save)
    menu.pending = nil
    menu.updateSlot(9, modified: 12345, result: 1)
    check(menu.items.contains(.load) && !menu.failed)
    for (item, command) in [
      (PauseMenu.Item.save, GameCommand.save), (.load, .load), (.exit, .stop),
    ] {
      menu.activate(item)
      check(menu.focus == .cancel && menu.pending == nil)
      menu.handle(.select)
      check(menu.page == .main && menu.pending == nil)
      menu.activate(item)
      menu.handle(.right)
      menu.handle(.select)
      check(menu.pending == command)
      menu.pending = nil
    }
    menu.activate(.load)
    menu.updateSlot(0, modified: 0, result: 0)
    check(menu.page == .main && menu.pending == nil && !menu.items.contains(.load))
    menu.activate(.settings)
    menu.handle(.left)
    check(menu.pending == .volumeDown)
    menu.activate(.frameRate)
    check(menu.pending == .frameRate)
    menu.activate(.speed)
    check(menu.pending == .fastForward)
    menu.activate(.rumble)
    check(!menu.rumble)
    menu.handle(.back)
    check(menu.page == .main && menu.focus == .settings)
    menu.handle(.back)
    check(menu.pending == .pause)

    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let pixels = Data(Array(repeating: [UInt8(255), 0, 0, 0], count: 16).joined())
    for wide in [true, false] {
      let url = try GameScreenshots.save(
        pixels, width: 8, height: 2, title: "../../Example",
        widescreen: wide, folder: root)
      let png = try Data(contentsOf: url)
      guard let rep = NSBitmapImageRep(data: png) else { fail("Invalid PNG") }
      check(rep.pixelsWide * (wide ? 9 : 3) == rep.pixelsHigh * (wide ? 16 : 4))
      check(rep.colorAt(x: 0, y: 0)?.alphaComponent == 1)
      check(
        url.deletingLastPathComponent().standardizedFileURL.path == root.standardizedFileURL.path)
    }
    let files = try FileManager.default.contentsOfDirectory(atPath: root.path)
    check(files.count == 2)
    print("Passed pause shortcuts, navigation, confirmations, held input and PNG checks.")
  }

  static func mappingTests() throws {
    let pad = GCController.withExtendedGamepad().extendedGamepad!
    let defaults = PadLayout()
    let source = PadSource(extended: pad)
    let mapper = PadMapper(defaults, source: source)
    check(PadInput.allCases.filter { defaults.owner(of: $0) == nil } == [.leftClick, .rightClick])
    for (input, expected) in [
      (PadInput.south, 7), (.west, 6), (.east, 8), (.north, 11), (.menu, 4),
      (.leftTrigger, 5), (.rightTrigger, 5), (.leftShoulder, 13), (.rightShoulder, 12),
    ] {
      guard let button = input.button(on: pad) else { fail("Missing \(input)") }
      button.setValue(1)
      check(mapper.read() == UInt32(1 << expected))
      button.setValue(0)
    }
    pad.dpad.setValueForXAxis(1, yAxis: -1)
    pad.rightThumbstick.setValueForXAxis(-0.5, yAxis: 0.5)
    check(mapper.read() == 0x0a05)
    pad.dpad.setValueForXAxis(0, yAxis: 0)
    pad.rightThumbstick.setValueForXAxis(0.49, yAxis: -0.49)
    check(mapper.read() == 0)
    var custom = defaults
    custom.threshold = 40
    check(PadMapper(custom, source: source).read() == 0x0500)
    custom.rightStick = true
    custom.invertX = true
    custom.invertY = true
    custom.sensitivity = 50
    custom.deadzone = 20
    pad.rightThumbstick.setValueForXAxis(0.2, yAxis: 0)
    check(PadMapper(custom, source: source).read() == 0)
    pad.rightThumbstick.setValueForXAxis(1, yAxis: 0)
    pad.leftThumbstick.setValueForXAxis(0, yAxis: -1)
    check(PadMapper(custom, source: source).read() == 0x00d5_0400)
    pad.rightThumbstick.setValueForXAxis(0, yAxis: -1)
    check(PadMapper(custom, source: source).read() == 0x2b00_0400)
    pad.rightThumbstick.setValueForXAxis(0, yAxis: 0)
    pad.leftThumbstick.setValueForXAxis(0, yAxis: 0)
    custom = custom.assigning([.rightTrigger], to: .a)
    check(custom[.z] == [.leftTrigger, .south] && custom[.a] == [.rightTrigger])
    pad.rightTrigger.setValue(1)
    check(PadMapper(custom, source: source).read() == 0x0080)
    pad.buttonA.setValue(1)
    check(PadMapper(custom, source: source).read() == 0x00a0)
    custom = custom.assigning([nil, .south], to: .z)
    check(custom[.z] == [.south])
    custom = custom.assigning([.rightTrigger, .west], to: .a)
    check(custom[.b].isEmpty && custom[.a] == [.rightTrigger, .west])
    custom = custom.assigning([.west, .west], to: .a)
    check(custom[.a] == [.rightTrigger, .west])
    custom = custom.assigning([.menu], to: .shortcuts)
    check(custom[.start] == [.options])
    pad.buttonMenu.setValue(1)
    check(PadMapper(custom, source: source).read() == 0x80a0)

    let twin = defaults.assigning([.south, .west], to: .z)
    check(twin[.a] == [.leftTrigger] && twin[.b] == [.rightTrigger])
    check(twin.assigning([.leftTrigger, .rightTrigger], to: .z) == defaults)
    let shifted = defaults.assigning([.west, .south], to: .a)
    check(shifted[.b].isEmpty && shifted[.a] == [.west, .south])
    check(shifted.assigning([nil, nil], to: .a)[.a].isEmpty)
    var recorder = PadRecorder()
    check(recorder.sample([.east]) == nil && recorder.sample([.east]) == nil)
    check(recorder.sample([.east, .west]) == .west)
    check(recorder.sample([]) == nil && recorder.sample([.north, .south]) == nil)
    check(recorder.sample([]) == nil && recorder.sample([.east]) == .east)

    var legacy = PlaySettings()
    legacy.swapAB = true
    legacy.deadzone = 22
    let data = try JSONEncoder().encode(legacy)
    check(!String(decoding: data, as: UTF8.self).contains("layouts"))
    var settings = try JSONDecoder().decode(PlaySettings.self, from: data)
    check(settings[player: 0][.a] == [.west] && settings[player: 3].deadzone == 22)
    settings[player: 0] = defaults
    settings[player: 2] = custom
    settings.players = 4
    settings.keyboardOnly = true
    settings.rumble = false
    settings.upscale = 8
    settings.resetGameplayAndDisplay()
    check(
      settings.upscale == 2 && settings.players == 4 && settings.keyboardOnly && !settings.rumble)
    let restored = try JSONDecoder().decode(PlaySettings.self, from: JSONEncoder().encode(settings))
    check(restored == settings)
    check(restored[player: 0] == defaults && restored[player: 1][.b] == [.south])
    check(restored[player: 2] == custom && restored[player: 3].deadzone == 22)
  }

  @MainActor static func controllerTests() throws {
    // Exercise the same element discovery and conversion used for hardware.
    var down: Set<String> = []
    var c: (Float, Float) = (0, 0)
    var d: (Float, Float) = (0, 0)
    var stick: (Float, Float) = (0, 0)
    func key(_ label: String) -> PadButton {
      PadButton(aliases: [label], pressed: { down.contains(label) })
    }
    let n64 = PadHardware(
      category: "Nintendo", name: "N64 Controller",
      buttons: [
        "A Button", "B Button", "L Button", "R Button", "Z Button",
        "ZR Button", "START Button", "Home Button", "Share Button",
      ].map(key),
      directions: [
        PadAxes(aliases: ["C Buttons"], analog: false, read: { c }),
        PadAxes(aliases: ["Control Stick"], read: { stick }),
        PadAxes(aliases: ["Direction Pad"], analog: false, read: { d }),
      ])
    guard let source = PadSource(n64) else { fail("Missing N64 pad") }
    check(source.family == .n64 && !source.dualStick && !source.digitalOnly)
    let original = PadLayout.automatic(for: source)
    let reader = PadMapper(original, source: source)
    for (label, bit) in [
      ("A Button", 7), ("B Button", 6), ("START Button", 4), ("L Button", 13),
      ("R Button", 12), ("Z Button", 5), ("ZR Button", 15),
    ] {
      down = [label]
      check(reader.read() == UInt32(1 << bit))
    }
    down = ["Home Button", "Share Button"]
    check(reader.read() == 0)
    for (x, y, bit) in [(1, 0, 0), (-1, 0, 1), (0, -1, 2), (0, 1, 3)] {
      c = (Float(x), Float(y))
      d = (0, 0)
      check(reader.read() == 1 << (bit + 8))
      d = c
      c = (0, 0)
      check(reader.read() == 1 << bit)
    }
    d = (1, 0)
    c = (-1, 1)
    stick = (-1, 0)
    down = ["Z Button", "A Button"]
    check(reader.read() == 0x00ab_0aa1)
    var independent = n64
    independent.directions[0].pressed = { $0 == .stickLeft || $0 == .stickRight }
    down = []
    d = (0, 0)
    stick = (0, 0)
    check(PadMapper(original, source: PadSource(independent)!).read() == 0x0300)
    var discrete = n64
    discrete.directions.removeFirst()
    discrete.buttons += ["C Up", "C Down", "C Left", "C Right"].map(key)
    down = ["C Down"]
    stick = (0, 0)
    d = (0, 0)
    guard let alternative = PadSource(discrete) else { fail("Missing discrete C controls") }
    check(PadMapper(original, source: alternative).read() == 1 << 10)

    let names = [
      "Button A", "Button B", "Button X", "Button Y", "Button Menu",
      "Button Options", "Left Trigger", "Right Trigger", "Left Shoulder", "Right Shoulder",
    ]
    var full = PadHardware(
      category: "Xbox One", name: "Xbox Wireless Controller",
      buttons: names.map(key),
      directions: [
        PadAxes(aliases: ["Left Thumbstick"], read: { stick }),
        PadAxes(aliases: ["Right Thumbstick"], read: { c }),
        PadAxes(aliases: ["Direction Pad"], analog: false, read: { d }),
      ])
    for alias in ["View Button", "Button Minus", "Button Create", "Select Button"] {
      var variant = full
      variant.buttons[5] = key(alias)
      guard let source = PadSource(variant) else { fail("Missing pad for " + alias) }
      check(PadLayout.automatic(for: source)[.shortcuts] == [.options])
    }
    let xbox = PadSource(full)!
    check(xbox.family == .xbox && xbox.dualStick)
    check(PadLayout.automatic(for: xbox)[.b] == [.east])
    c = (1, -1)
    down = ["Button B"]
    check(PadMapper(.automatic(for: xbox), source: xbox).read() == 0x0540)
    full.category = "DualSense"
    full.name = "Wireless Controller"
    let sony = PadSource(full)!
    check(sony.family == .playStation && PadLayout.automatic(for: sony)[.b] == [.west])
    full.category = "Switch Pro Controller"
    full.name = "Pro Controller"
    let pro = PadSource(full)!
    check(pro.family == .nintendo && PadLayout.automatic(for: pro)[.a] == [.east])
    full.name = "8BitDo Pro 2"
    full.buttons[0].symbol = "a.circle"
    full.buttons[1].symbol = "b.circle"
    let eight = PadSource(full)!
    check(eight.family == .eightBitDo && PadLayout.automatic(for: eight)[.a] == [.south])
    for pad in [source, xbox, sony, pro, eight] {
      let layout = PadLayout.automatic(for: pad)
      let inputs = PadAction.allCases.flatMap { layout[$0] }
      check(Set(inputs).count == inputs.count)
      check(Set(inputs).isSubset(of: pad.available))
      check(PadAction.allCases.allSatisfy { !layout[$0].isEmpty })
    }

    var compact = full
    compact.name = "SNES Controller"
    compact.directions.removeFirst(2)
    let retro = PadSource(compact)!
    var digital = PadLayout.automatic(for: retro)
    down = []
    d = (1, -1)
    check(retro.digitalOnly && PadMapper(digital, source: retro).read() == 0xba46_0000)
    digital.dpadAsStick = false
    check(PadMapper(digital, source: retro).read() == 0x0005)
    compact.buttons = [key("Home Button")]
    check(PadSource(compact) == nil)

    let first = GCController.withExtendedGamepad()
    let second = GCController.withExtendedGamepad()
    let third = GCController.withExtendedGamepad()
    let pads = GamePads()
    var connects: [Int] = []
    var disconnects: [Int] = []
    pads.onConnect = { i, _ in connects.append(i) }
    pads.onDisconnect = { disconnects.append($0) }
    pads.attach([(first, xbox), (second, sony), (third, xbox)])
    let primary = pads.devices[0]!
    let duplicate = pads.devices[2]!
    check(primary.slot == 0 && duplicate.slot == 1)
    pads.attach([(second, sony), (third, xbox)])
    check(pads.devices[0] == nil && pads.devices[2]?.slot == 1)
    pads.attach([(third, xbox), (second, sony), (first, xbox)])
    check(pads.devices[0]?.slot == 0 && pads.ports[2] === third)
    check(connects == [0, 1, 2, 0] && disconnects == [0])
    var settings = PlaySettings()
    let device = PadDevice(source, slot: 0)
    var custom = settings.layout(for: primary, port: 0)
    custom.swapAB()
    custom.rumbleEnabled = false
    custom.sensitivity = 73
    settings.save(custom, for: primary, port: 0)
    check(settings.layout(for: duplicate, port: 2) != custom)
    check(settings.layout(for: primary, port: 3) == custom)
    check(settings.layout(for: device, port: 0) == original)
    settings[profiles: duplicate].add("Second controller", layout: PadLayout(), slot: 1)
    settings[profiles: primary].add("Another", layout: PadLayout(), slot: 0)
    let saved = settings[profiles: primary].profiles.first!
    settings[profiles: primary].selections[0] = .saved(saved.id)
    settings.resetGameplayAndDisplay()
    let data = try JSONEncoder().encode(settings)
    let loaded = try JSONDecoder().decode(PlaySettings.self, from: data)
    check(loaded == settings && loaded.layout(for: primary, port: 1) == custom)
    check(loaded.forPlayer().layout(for: primary, port: 0) == custom)
    check(loaded.forPlayer()[profiles: primary].profiles.count == 2)
    check(loaded.forPlayer()[profiles: primary].profiles.allSatisfy { $0.name.isEmpty })
    let remaining = loaded.forPlayer(discoveryOrder: [duplicate])
    check(remaining.layout(for: primary, port: 0) == PadLayout())
    check(remaining.layout(for: duplicate, port: 1) == custom)
    settings[profiles: primary].remove(saved)
    check(settings.selection(primary, port: 0) == .automatic)
    settings[player: 1] = custom
    check(settings.layout(for: PadDevice(sony, slot: 0), port: 1) == custom)
    check(settings.layout(for: device, port: 1) == original)
    print("Passed native N64, extended gamepad, symbol, duplicate controller and profile tests.")
  }

  static func rendererTests() {
    let legacy = ["CartelloPlayer", "test.z64", "{}"]
    check(Renderer.parse(legacy) == .kosmickrisp)
    #if CARTELLO_INTERNAL
      check(Renderer.parse(legacy + ["moltenvk"]) == .moltenvk)
      check(Renderer.moltenvk.driverID == 14)
    #else
      check(Renderer.allCases == [.kosmickrisp])
      check(Renderer.parse(legacy + ["moltenvk"]) == nil)
    #endif
    check(Renderer.primary.driverID == 28)
    check(Renderer.parse(legacy + ["kosmickrisp"]) == .kosmickrisp)
    check(Renderer.parse(legacy + ["external"]) == nil)
    let inherited = [
      "VK_ADD_DRIVER_FILES": "bad", "VK_DRIVER_FILES": "bad", "VK_ICD_FILENAMES": "bad",
      "VK_LOADER_DRIVERS_SELECT": "*", "MESA_KK_EXPERIMENTAL": "all",
      "SDL_VULKAN_LIBRARY": "bad", "GRANITE_VULKAN_DEVICE_INDEX": "5",
      "PARALLEL_RDP_ALLOW_EXTERNAL_HOST": "1", "HOME": "/test",
    ]
    for renderer in Renderer.allCases {
      let clean = renderer.environment(inherited)
      check(clean["HOME"] == "/test")
      check(clean["VK_DRIVER_FILES"] == nil && clean["VK_ICD_FILENAMES"] == nil)
      check(clean["SDL_VULKAN_LIBRARY"] == nil && clean["MESA_KK_EXPERIMENTAL"] == nil)
      check((clean["VK_LOADER_SEARCH_ONLY_IN_BUNDLE"] == "1") == (renderer == .kosmickrisp))
      // Only a diagnostic launch may force the copy path for comparisons.
      check(clean["PARALLEL_RDP_ALLOW_EXTERNAL_HOST"] == nil)
      let timers = [
        "PARALLEL_RDP_BENCH": "9", "CARTELLO_GPU_TIMERS": "2",
        "CARTELLO_DIAGNOSTICS": "1", "CARTELLO_TEST_DATA": "/test",
      ]
      check(renderer.environment(["PARALLEL_RDP_BENCH": "2"])["PARALLEL_RDP_BENCH"] == nil)
      #if CARTELLO_PROFILE
        check(
          renderer.environment(timers)["PARALLEL_RDP_BENCH"]
            == (renderer == .kosmickrisp ? "2" : nil))
      #else
        check(renderer.environment(timers)["PARALLEL_RDP_BENCH"] == nil)
      #endif
      let forceCopy = ["PARALLEL_RDP_ALLOW_EXTERNAL_HOST": "0"]
      check(renderer.environment(forceCopy)["PARALLEL_RDP_ALLOW_EXTERNAL_HOST"] == nil)
      let diagnostic = renderer.environment([
        "CARTELLO_DIAGNOSTICS": "1", "PARALLEL_RDP_ALLOW_EXTERNAL_HOST": "0",
      ])
      check(diagnostic["PARALLEL_RDP_ALLOW_EXTERNAL_HOST"] == "0")
    }
    var test = LaunchProgress(requested: .kosmickrisp)
    test.receive("CARTELLO_V1 GPU 14 1.4 import warm shared timeline | Apple | MoltenVK")
    check(test.active == nil)
    test.receive("CARTELLO_V1 ERROR identity")
    check(test.failure == "identity" && !test.entered && !test.ready)
    var session = LaunchProgress(requested: .primary)
    session.receive("CARTELLO_V1 GPU 28 1.4 import warm shared timeline | Apple | KosmicKrisp")
    check(session.active == .kosmickrisp)
    print("Passed renderer defaults, driver identity and environment isolation tests.")
  }

  @MainActor static func exerciseSession(_ file: URL) async throws {
    _ = NSApplication.shared
    let store = file.deletingLastPathComponent().appending(path: "test.json")
    let library = Library(store: store)
    let env = ProcessInfo.processInfo.environment
    guard
      let renderer = Renderer(rawValue: env["CARTELLO_TEST_DRIVER"] ?? Renderer.primary.rawValue),
      let testRoot = env["CARTELLO_TEST_DATA"]
    else { fail("Missing test root or invalid driver") }
    check(library.progress.requested == .kosmickrisp)
    #if CARTELLO_INTERNAL
      check(library.nextRenderer == .kosmickrisp)
      library.nextRenderer = renderer
    #endif
    library.pads.start()
    defer { library.pads.stop() }
    let gameURL = file.resolvingSymlinksInPath().standardizedFileURL
    let previousPlay = library.games.first(where: { $0.url == gameURL })?.lastPlayed
    let start = ContinuousClock.now
    library.add([file], play: true)
    for _ in 0..<400 {
      if library.ready || library.error != nil { break }
      try await Task.sleep(for: .milliseconds(50))
    }
    #if CARTELLO_INTERNAL
      check(library.nextRenderer == .kosmickrisp)
    #endif
    if env["CARTELLO_TEST_BAD_DRIVER"] == "1" {
      check(library.error != nil && library.playing == nil)
      check(library.progress.failure == "driver" && library.progress.active == nil)
      check(!library.progress.entered && !library.ready)
      check(library.games.first(where: { $0.url == gameURL })?.lastPlayed == previousPlay)
      return
    }
    guard library.ready else {
      fail(library.error ?? "Timed out starting player")
    }
    check(library.progress.active == renderer && library.progress.entered)
    print(library.progress.details)
    print("Ready in \(start.duration(to: .now))")
    check(library.games.first(where: { $0.url == gameURL })?.lastPlayed != previousPlay)
    try await Task.sleep(for: .milliseconds(500))
    library.send(.save)
    let states = URL(filePath: testRoot).appending(path: "data/states")
    let manager = FileManager.default
    var saved = false
    for _ in 0..<100 {
      let files = try manager.contentsOfDirectory(atPath: states.path)
      if files.contains(where: { $0.hasSuffix(".state0") }) {
        saved = true
        break
      }
      try await Task.sleep(for: .milliseconds(50))
    }
    check(saved)
    let stateFiles = try manager.contentsOfDirectory(at: states, includingPropertiesForKeys: nil)
    guard let state = stateFiles.first(where: { $0.pathExtension == "state0" }),
      manager.fileExists(atPath: URL(filePath: testRoot).appending(path: ".cartello-test").path)
    else { fail("Expected a disposable state") }
    let previous = try Data(contentsOf: state)
    try manager.setAttributes([.posixPermissions: 0o400], ofItemAtPath: state.path)
    library.send(.save)
    for _ in 0..<100 where !library.progress.pendingSaves {
      try await Task.sleep(for: .milliseconds(50))
    }
    check(library.progress.pendingSaves && library.error != nil)
    check(try Data(contentsOf: state) == previous)
    try manager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: state.path)
    library.send(.retrySaves)
    for _ in 0..<100 where library.progress.pendingSaves {
      try await Task.sleep(for: .milliseconds(50))
    }
    check(!library.progress.pendingSaves && library.error == nil)
    check(try Data(contentsOf: state) != previous)
    print("Read-only slot preserved and retry committed while playing.")

    library.send(.load)
    for _ in 0..<120 {
      if library.progress.loaded { break }
      try await Task.sleep(for: .milliseconds(50))
    }
    check(library.progress.loaded && library.progress.presented)
    // Request a separate slot and screenshot without resuming. Both must
    // finish while the overlay is active, before the stop command arrives.
    let shots = URL(filePath: testRoot).appending(path: "data/Screenshots")
    func captures() -> Set<URL> {
      Set((try? manager.contentsOfDirectory(at: shots, includingPropertiesForKeys: nil)) ?? [])
    }
    let before = captures()
    let slot = state.deletingPathExtension().appendingPathExtension("state1")
    let oldSlot = try? Data(contentsOf: slot)
    library.send(.pause)
    library.send(.capture)
    library.send(.nextSlot)
    library.send(.save)
    for _ in 0..<200 {
      if !captures().subtracting(before).isEmpty, let bytes = try? Data(contentsOf: slot),
        bytes != oldSlot
      {
        break
      }
      try await Task.sleep(for: .milliseconds(40))
    }
    guard let file = captures().subtracting(before).first,
      let data = try? Data(contentsOf: file), let png = NSBitmapImageRep(data: data),
      png.pixelsWide > 0,
      let savedSlot = try? Data(contentsOf: slot), !savedSlot.isEmpty, savedSlot != oldSlot
    else { fail("Missing paused PNG or new state in slot 1") }
    let wide = library.settings.widescreen
    check(png.pixelsWide * (wide ? 9 : 3) == png.pixelsHigh * (wide ? 16 : 4))
    print("Verified paused capture and slot 1 write before resume.")
    library.stop()
    for _ in 0..<200 {
      if library.playing == nil { break }
      try await Task.sleep(for: .milliseconds(50))
    }
    check(library.playing == nil && library.error == nil)
    check(library.progress.drained && library.progress.exited)
    print("Library verified driver, present, load, pause and clean termination.")
  }
}
