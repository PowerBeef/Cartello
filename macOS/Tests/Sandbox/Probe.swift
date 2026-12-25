import AppKit

// Only compiled by sandbox_access.py in an isolated copy with a fresh bundle ID.
@main @MainActor
final class AccessProbe: NSObject, NSApplicationDelegate {
  static let shared = AccessProbe()
  private var store: URL { URL.applicationSupportDirectory.appending(path: "Probe/Library.json") }

  static func main() {
    let app = NSApplication.shared
    app.delegate = shared
    guard shared.store.path.contains("/Library/Containers/") else { finish("missing sandbox") }
    Task {
      try? await Task.sleep(for: .seconds(75))
      finish("timed out")
    }
    app.run()
  }

  static func finish(_ result: String) -> Never {
    FileHandle.standardOutput.write(Data(("Probe " + result + "\n").utf8))
    exit(result == "ok" ? 0 : 1)
  }

  func application(_ application: NSApplication, open urls: [URL]) {
    Task {
      let library = Library(store: store)
      library.add(urls)
      while library.importing { try? await Task.sleep(for: .milliseconds(20)) }
      if let error = library.error { Self.finish(error) }
      guard library.games.count == 3 else { Self.finish("expected three imports") }
      library.favorite(library.games[0])
      Self.finish("ok")
    }
  }

  func applicationDidFinishLaunching(_ notification: Notification) {
    guard CommandLine.arguments.contains("--restore") else { return }
    Task {
      do {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appending(path: UUID().uuidString)
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        try Data().write(to: root.appending(path: ".cartello-test"))
        setenv("CARTELLO_TEST_DATA", root.path, 1)
        let prior = try PreviousData.readLibrary(store)
        guard !prior.contains(where: { fm.isReadableFile(atPath: $0.url.path) }) else {
          Self.finish("fixture was already accessible")
        }
        let library = Library(store: store)
        guard library.games.count == 3, library.games[0].favorite else {
          Self.finish("restore failed")
        }
        // Avoid switching Spaces for every access and save fixture.
        library.settings.fullscreen = false
        for game in library.games {
          guard fm.isReadableFile(atPath: game.url.path), !fm.isWritableFile(atPath: game.url.path)
          else { Self.finish("expected read-only access on relaunch") }
          // This isolated app only receives generated fixtures. Opening must fail
          // even after a move. Never write any bytes to the selected resource.
          if let handle = try? FileHandle(forWritingTo: game.url) {
            try? handle.close()
            Self.finish("unexpected write permission")
          }
          guard CartridgeHeader.read(game.url) == "NFXE" else {
            Self.finish("header " + game.format)
          }
          guard let id = CartridgeHeader.cheatID(for: game.url), id == "02B1538F-C94B88D0-C:45"
          else {
            Self.finish("wrong cheat identity")
          }
          var cheats = try CheatBook(identifier: id)
          guard let entry = cheats.entries.first(where: { $0.title == "Found All Numbers" }) else {
            Self.finish("missing offline cheat")
          }
          cheats.select(entry, on: true)
          try cheats.save()
          guard try CheatBook(identifier: id).enabled(entry) else { Self.finish("cheat profile") }
          library.launch(game)
          while !library.ready && library.playing != nil {
            try await Task.sleep(for: .milliseconds(20))
          }
          guard library.ready else { Self.finish(library.error ?? "player access failed") }
          for _ in 0..<500 where !library.progress.presented {
            try await Task.sleep(for: .milliseconds(40))
          }
          guard library.progress.presented else { Self.finish("no game frame") }
          library.send(.pause)
          library.send(.capture)
          library.send(.save)
          library.send(.load)
          for _ in 0..<100 where !library.progress.loaded {
            try await Task.sleep(for: .milliseconds(40))
          }
          library.stop()
          while library.playing != nil { try await Task.sleep(for: .milliseconds(20)) }
          if let error = library.error { Self.finish(error) }
          guard library.progress.loaded else { Self.finish("save/load failed") }
          let files = try fm.contentsOfDirectory(
            at: root.appending(path: "data/states"), includingPropertiesForKeys: nil)
          guard files.count == 1, files[0].pathExtension == "state0" else {
            Self.finish("unexpected state paths")
          }
          try fm.removeItem(at: files[0])
          let captures = try fm.contentsOfDirectory(
            at: root.appending(path: "data/Screenshots"), includingPropertiesForKeys: nil)
          guard captures.count == 1, captures[0].pathExtension == "png" else {
            Self.finish("missing paused screenshot")
          }
          try fm.removeItem(at: captures[0])
        }
      } catch { Self.finish(error.localizedDescription) }
      Self.finish("ok")
    }
  }
}
