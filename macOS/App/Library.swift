import AppKit
import Observation
import UniformTypeIdentifiers

struct Game: Identifiable, Codable, Equatable, Sendable {
  var url: URL
  var favorite = false
  var lastPlayed: Date?
  var id: URL { url }
  var name: String { url.deletingPathExtension().lastPathComponent }
  var format: String { url.pathExtension.uppercased() }
  static let types = ["z64", "v64", "n64", "bin", "zip", "7z"]

  static func discover(_ urls: [URL]) -> [Game] {
    var files = Set<URL>()
    func add(_ url: URL) {
      guard types.contains(url.pathExtension.lowercased()), CartridgeHeader.canImport(url) else {
        return
      }
      files.insert(url.resolvingSymlinksInPath().standardizedFileURL)
    }
    for url in urls where url.isFileURL {
      if Task.isCancelled { return [] }
      if (try? url.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory == true {
        let entries = FileManager.default.enumerator(
          at: url, includingPropertiesForKeys: [.isRegularFileKey],
          options: [.skipsHiddenFiles, .skipsPackageDescendants])
        while !Task.isCancelled, let file = entries?.nextObject() as? URL { add(file) }
      } else {
        add(url)
      }
    }
    return files.map { Game(url: $0) }.sorted {
      $0.name.localizedStandardCompare($1.name) == .orderedAscending
    }
  }
}

enum SectionID: String, CaseIterable, Identifiable {
  case all = "All Games"
  case recent = "Recently Played"
  case favorites = "Favorites"
  case controllers = "Controllers"
  var id: Self { self }
  var symbol: String {
    switch self {
    case .all: "square.grid.2x2.fill"
    case .recent: "clock.fill"
    case .favorites: "heart.fill"
    case .controllers: "gamecontroller.fill"
    }
  }
}

@Observable @MainActor
final class Library {
  private(set) var games: [Game] = []
  private var scans: [UUID: Task<[Game], Never>] = [:]
  var importing: Bool { !scans.isEmpty }
  func cancelImports() { for scan in scans.values { scan.cancel() } }
  private(set) var playing: Game?
  private(set) var ready = false
  private(set) var stopping = false
  #if CARTELLO_INTERNAL
    var nextRenderer = Renderer.primary
  #endif
  private(set) var progress = LaunchProgress(requested: .primary)
  private var timeout: Task<Void, Never>?
  private var player: Process?
  private var input: FileHandle?
  private let store: URL
  private var access: ROMAccess?
  private var canSave = true
  private(set) var migrating = false
  var cheatGame: Game?
  var reviewingUpdate = false
  var canUpdate: Bool {
    playing == nil && !stopping && !importing && !migrating && !reviewingUpdate
      && error == nil && importSummary == nil && cheatGame == nil
  }
  private var covers: URL { store.deletingLastPathComponent().appending(path: "Covers") }
  var importSummary: String?
  var section = SectionID.all
  var query = ""
  var error: String?
  let pads = GamePads()
  var settings: PlaySettings {
    didSet {
      if settings.keyboardOnly != oldValue.keyboardOnly {
        pads.reserveKeyboard = settings.keyboardOnly
      }
      if let data = try? JSONEncoder().encode(settings) {
        UserDefaults.standard.set(data, forKey: "playSettings")
      }
    }
  }

  // Import only the previous Mac app's library and game data. Never replace
  // Cartello files or run an import for a test store or a portable session.
  private static func importLegacyData(into root: URL) throws {
    let manager = FileManager.default
    let support = root.deletingLastPathComponent()
    let marker = root.appending(path: ".imported-v1")
    guard !manager.fileExists(atPath: marker.path) else { return }
    let items = [
      ("Gopher64 Metal/Library.json", "Library.json"),
      ("gopher64/saves", "saves"),
      ("gopher64/states", "states"),
    ]
    try manager.createDirectory(at: root, withIntermediateDirectories: true)
    for (old, new) in items {
      let source = support.appending(path: old)
      let target = root.appending(path: new)
      guard manager.fileExists(atPath: source.path), !manager.fileExists(atPath: target.path)
      else { continue }
      let staging = root.appending(path: ".import-" + UUID().uuidString)
      defer { try? manager.removeItem(at: staging) }
      try manager.copyItem(at: source, to: staging)
      try manager.moveItem(at: staging, to: target)
    }
    try Data().write(to: marker, options: .atomic)
  }

  init(store customStore: URL? = nil) {
    let root = URL.applicationSupportDirectory.appending(path: "Cartello")
    let store = customStore ?? root.appending(path: "Library.json")
    self.store = store
    let importPrevious =
      customStore == nil
      && ProcessInfo.processInfo.environment["CARTELLO_TEST_DATA"] == nil
      && Bundle.main.executableURL.map {
        !FileManager.default.fileExists(
          atPath: $0.deletingLastPathComponent().appending(path: "portable.txt").path)
      } == true
    var defaults = UserDefaults.standard.data(forKey: "playSettings")
    if importPrevious && defaults == nil {
      let original = "io.github.PowerBeef.gopher64-metal"
      defaults = UserDefaults.standard.persistentDomain(forName: original)?["playSettings"] as? Data
      if let defaults { UserDefaults.standard.set(defaults, forKey: "playSettings") }
    }
    settings =
      defaults.flatMap { try? JSONDecoder().decode(PlaySettings.self, from: $0) } ?? PlaySettings()
    if importPrevious {
      do { try Self.importLegacyData(into: root) } catch {
        self.error = "Couldn’t import the previous library and saves. " + error.localizedDescription
      }
    }
    do {
      access = try ROMAccess(store: store)
      if FileManager.default.fileExists(atPath: store.path) {
        var restored = try PreviousData.readLibrary(store)
        let original = restored
        try access?.restore(&restored, covers: covers)
        games = restored
        if original != restored { save() } else { try access?.persist(for: restored) }
      }
    } catch {
      canSave = false
      self.error =
        "Couldn’t restore the library. The original files are protected. "
        + error.localizedDescription
    }
    pads.reserveKeyboard = settings.keyboardOnly
  }

  var results: [Game] {
    let filtered = games.filter { query.isEmpty || $0.name.localizedStandardContains(query) }
    switch section {
    case .recent:
      return filtered.filter { $0.lastPlayed != nil }
        .sorted { ($0.lastPlayed ?? .distantPast) > ($1.lastPlayed ?? .distantPast) }
    case .favorites: return filtered.filter(\.favorite)
    default: return filtered
    }
  }

  func choose(folder: Bool = false, play: Bool = false) {
    let panel = NSOpenPanel()
    panel.canChooseFiles = !folder
    panel.canChooseDirectories = folder
    panel.allowsMultipleSelection = !play
    panel.prompt = play ? "Play" : "Add to Library"
    if !folder {
      panel.allowedContentTypes = Game.types.compactMap { UTType(filenameExtension: $0) }
    }
    panel.begin { [weak self] response in
      if response == .OK { self?.add(panel.urls, play: play) }
    }
  }

  func add(_ urls: [URL], play: Bool = false) {
    guard !urls.isEmpty, !reviewingUpdate, !migrating, canSave else { return }
    let selections = urls.filter(\.isFileURL)
    let scopes = selections.filter { $0.startAccessingSecurityScopedResource() }
    let id = UUID()
    let scan = Task.detached(priority: .userInitiated) { Game.discover(selections) }
    scans[id] = scan
    Task {
      defer { for scope in scopes { scope.stopAccessingSecurityScopedResource() } }
      let found = await scan.value
      scans.removeValue(forKey: id)
      guard !scan.isCancelled else { return }
      guard let first = found.first else {
        error =
          "No readable games found. Choose an N64 game or an unencrypted ZIP or 7Z containing one."
        return
      }
      for url in selections {
        do { try access?.select(url) } catch {
          self.error =
            "This location may need to be selected again after relaunch. "
            + error.localizedDescription
        }
      }
      let existing = Set(games.map(\.id))
      games += found.filter { !existing.contains($0.id) }
      games.sort { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
      save()
      section = .all
      query = ""
      if play { launch(first) }
    }
  }

  func locate(_ game: Game) {
    let panel = NSOpenPanel()
    panel.message =
      "Locate “\(game.name)” to restore access. Your favorites, history and custom cover will be kept."
    panel.allowedContentTypes = Game.types.compactMap { UTType(filenameExtension: $0) }
    panel.prompt = "Locate"
    panel.begin { [weak self] response in
      guard response == .OK, let url = panel.url, let self else { return }
      do { try self.relink(game, to: url) } catch {
        self.error = "Couldn’t relink this game. " + error.localizedDescription
      }
    }
  }

  func relink(_ game: Game, to url: URL) throws {
    let scoped = url.startAccessingSecurityScopedResource()
    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
    guard canSave, player == nil, !reviewingUpdate, !migrating,
      let i = games.firstIndex(where: { $0.url == game.url }),
      let replacement = Game.discover([url]).first
    else { throw CocoaError(.fileReadCorruptFile) }
    guard replacement.url == game.url || !games.contains(where: { $0.url == replacement.url })
    else { throw CocoaError(.fileWriteFileExists) }
    try access?.select(url)
    try CoverArt.preserveCustom(from: game.url, to: replacement.url, in: covers)
    games[i].url = replacement.url
    games.sort { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    save()
  }

  func choosePreviousData() {
    let panel = NSOpenPanel()
    panel.canChooseDirectories = true
    panel.canChooseFiles = false
    panel.message =
      "Choose the old Cartello, gopher64 or Gopher64 Metal folder in Application Support. Only missing games, saves, states and custom covers will be imported."
    panel.prompt = "Import Missing Data"
    panel.begin { [weak self] response in
      guard response == .OK, let source = panel.url, let self, self.canSave, self.player == nil,
        !self.importing, !self.reviewingUpdate, !self.migrating
      else { return }
      self.migrating = true
      let root = self.store.deletingLastPathComponent()
      Task {
        let scope = source.startAccessingSecurityScopedResource()
        defer {
          if scope { source.stopAccessingSecurityScopedResource() }
          self.migrating = false
        }
        do {
          let result = try await Task.detached {
            try PreviousData.importFiles(from: source, into: root)
          }.value
          var seen = Set(self.games.map(\.url))
          let added = result.games.filter { seen.insert($0.url).inserted }
          self.games += added
          self.games.sort { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
          self.save()
          if self.error == nil {
            self.importSummary =
              "Added \(added.count) games and copied \(result.count) files. Existing files were kept. Add the original games folder to restore access."
          }
        } catch {
          self.error =
            "Import incomplete. You can retry without replacing files. "
            + error.localizedDescription
        }
      }
    }
  }

  private func save() {
    guard canSave else { return }
    do {
      try FileManager.default.createDirectory(
        at: store.deletingLastPathComponent(), withIntermediateDirectories: true)
      try JSONEncoder().encode(games).write(to: store, options: .atomic)
      try access?.persist(for: games)
    } catch { self.error = error.localizedDescription }
  }

  func favorite(_ game: Game) {
    guard let index = games.firstIndex(where: { $0.id == game.id }) else { return }
    games[index].favorite.toggle()
    save()
  }

  func remove(_ game: Game) {
    games.removeAll { $0.id == game.id }
    save()
  }

  func launch(_ game: Game) {
    guard !reviewingUpdate, !migrating, cheatGame == nil else { return }
    guard player == nil else {
      showGame()
      return
    }
    #if CARTELLO_INTERNAL
      let renderer = nextRenderer
      nextRenderer = .primary
    #else
      let renderer = Renderer.primary
    #endif
    progress = LaunchProgress(requested: renderer)
    guard FileManager.default.isReadableFile(atPath: game.url.path) else {
      locate(game)
      return
    }
    let process = Process()
    process.executableURL = Bundle.main.url(forAuxiliaryExecutable: "CartelloPlayer")
    guard process.executableURL != nil else {
      error = "CartelloPlayer is missing from the app bundle."
      return
    }
    do {
      var options = settings.forPlayer(discoveryOrder: pads.discoveryOrder)
      let connected = pads.ports.lastIndex(where: { $0 != nil }).map { $0 + 1 } ?? 1
      options.players = max(settings.players, connected)
      let json = String(decoding: try JSONEncoder().encode(options), as: UTF8.self)
      process.arguments = [game.url.path, json, renderer.rawValue]
      let transfer = try GameResource.transfer(game.url)
      var environment = renderer.environment(ProcessInfo.processInfo.environment)
      environment[GameResource.lengthKey] = String(transfer.count)
      process.environment = environment
      let pipe = Pipe()
      let output = Pipe()
      process.standardInput = pipe
      process.standardOutput = output
      process.terminationHandler = { [weak self] child in
        Task { @MainActor in
          guard let self, self.player === child else { return }
          self.progress.exited = true
          self.finish(child, game: game)
        }
      }
      try process.run()
      player = process
      input = pipe.fileHandleForWriting
      _ = fcntl(pipe.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
      do { try pipe.fileHandleForWriting.write(contentsOf: transfer) } catch {
        try? pipe.fileHandleForWriting.close()
        self.error = "Couldn’t grant the player access. Try Locate Game."
      }
      playing = game
      timeout = Task { [weak self] in
        do { try await Task.sleep(for: .seconds(60)) } catch { return }
        guard let self, player === process, !ready, !stopping, process.isRunning else { return }
        error = "The player is taking longer than expected. You can wait or stop the game."
      }
      Task {
        do {
          for try await line in output.fileHandleForReading.bytes.lines {
            guard player === process else { return }
            progress.receive(line)
            if line == "CARTELLO_V1 SAVE pending" {
              self.error = Self.saveWarning
            } else if line == "CARTELLO_V1 SAVE recovered", self.error == Self.saveWarning {
              self.error = nil
            } else if line == "CARTELLO_V1 SAVE failed" {
              self.error = "A save failed. Check free space and permissions before saving again."
            }
            if progress.ready && !ready && !stopping {
              timeout?.cancel()
              ready = true
              if let index = games.firstIndex(where: { $0.id == game.id }) {
                games[index].lastPlayed = Date()
                save()
              }
            }
          }
        } catch {
          if player === process { self.error = error.localizedDescription }
        }
        guard player === process else { return }
        progress.drained = true
        finish(process, game: game)
      }
    } catch { self.error = error.localizedDescription }
  }

  private static let saveWarning =
    "A save is waiting. Free disk space or restore write access, then choose Game → Retry Failed Saves before closing the game."

  private func finish(_ child: Process, game: Game) {
    guard progress.drained && progress.exited else { return }
    timeout?.cancel()
    timeout = nil
    let status = child.terminationStatus
    let normal = child.terminationReason == .exit
    if !stopping && (!normal || status != 0) {
      let reason = progress.failure ?? "exit \(status)"
      if reason == "save-read" {
        error =
          "Couldn’t read existing save data. Check the files and permissions before playing. No saves were replaced."
      } else if reason == "access" {
        error = "The player couldn’t read this game. Reconnect the drive or choose Locate Game."
      } else if normal && status == 1 {
        error =
          "Couldn’t open “\(game.name)”. Check the save directory and use a valid game up to 256 MB, or an unencrypted ZIP or 7Z up to 512 MB."
      } else if normal && ["driver", "loader", "identity"].contains(reason) {
        error =
          "Couldn’t start \(progress.requested.name) (\(reason)). Reinstall Cartello to restore the bundled graphics libraries."
      } else if normal && (20...23).contains(status) {
        error = "\(progress.requested.name) stopped at \(reason). Existing saves were preserved."
      } else {
        error = "The player couldn’t finish “\(game.name)” (\(reason))."
      }
    }
    if progress.pendingSaves || progress.saveFailure {
      error =
        "Some progress couldn’t be saved before the player closed. Check disk space and permissions. The previous files were kept."
    }
    player = nil
    try? input?.close()
    input = nil
    playing = nil
    ready = false
    stopping = false
    if ProcessInfo.processInfo.environment["CARTELLO_TEST_DATA"] == nil { NSApp.activate() }
  }

  func dismissError() {
    error = nil
  }

  func copyGraphicsDetails() {
    let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "local"
    let lines = [
      "Cartello \(version)", ProcessInfo.processInfo.operatingSystemVersionString,
      "Requested \(progress.requested.name)", progress.details,
      "Last failure " + (progress.failure ?? "none"),
    ]
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(lines.joined(separator: "\n"), forType: .string)
  }

  func send(_ command: GameCommand) {
    guard ready && !stopping else { return }
    do { try input?.write(contentsOf: Data([command.rawValue])) } catch {
      self.error = error.localizedDescription
    }
  }

  func stop() {
    guard let process = player else { return }
    stopping = true
    timeout?.cancel()
    try? input?.close()
    Task { [weak self] in
      try? await Task.sleep(for: .seconds(8))
      guard let self, player === process, process.isRunning, stopping else { return }
      error = "The player hasn’t stopped. Force Stop may lose unsaved progress."
    }
  }

  func forceStop() {
    guard stopping, let player, player.isRunning else { return }
    player.terminate()
  }

  func showGame() {
    if let player {
      NSRunningApplication(processIdentifier: player.processIdentifier)?.activate()
    }
  }
}
