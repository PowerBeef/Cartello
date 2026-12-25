import GameController
import Network
import SwiftUI
import UniformTypeIdentifiers

@main
struct Cartello: App {
  @State private var library = Library()
  #if !CARTELLO_INTERNAL
    @State private var updates = SoftwareUpdates()
    @Environment(\.scenePhase) private var scenePhase
  #endif
  @Environment(\.openWindow) private var openWindow

  var body: some Scene {
    Window("Cartello", id: "library") {
      LibraryWindow(library: library)
        .frame(minWidth: 540, minHeight: 320)
        .background(WindowMonitor())
        .disabled(library.migrating || library.reviewingUpdate)
        #if !CARTELLO_INTERNAL
          .environment(updates)
          .task(id: updates.automatic && library.canUpdate && scenePhase == .active) {
            if library.canUpdate && scenePhase == .active { await updates.schedule(in: library) }
          }
        #endif
        .overlay {
          if library.migrating {
            ProgressView("Importing previous data…").padding().background(
              .regularMaterial, in: .rect(cornerRadius: 12))
          }
        }
        .alert(
          "Previous Data",
          isPresented: Binding(
            get: { library.importSummary != nil }, set: { if !$0 { library.importSummary = nil } })
        ) {
          Button("OK") { library.importSummary = nil }
        } message: {
          Text(library.importSummary ?? "")
        }
        .sheet(item: $library.cheatGame) { game in CheatSheet(game: game) }
        .onOpenURL { url in library.add([url], play: true) }
        .onAppear { library.pads.start() }
        .alert(
          "Cartello",
          isPresented: Binding(
            get: { library.error != nil }, set: { if !$0 { library.error = nil } }
          )
        ) {
          if library.progress.pendingSaves && library.ready && !library.stopping {
            Button("Retry Saves") {
              library.dismissError()
              library.send(.retrySaves)
            }
            Button("Later", role: .cancel) { library.dismissError() }
          } else if library.stopping {
            Button("Force Stop", role: .destructive) { library.forceStop() }
            Button("Wait", role: .cancel) { library.dismissError() }
          } else {
            Button("OK") { library.dismissError() }
          }
        } message: {
          Text(library.error ?? "")
        }
    }
    .onChange(of: library.playing?.id) { previous, current in
      if previous != nil && current == nil { openWindow(id: "library") }
    }
    .windowResizability(.contentMinSize)
    .initialSize(width: 1040, height: 670)
    .commands {
      SidebarCommands()
      #if !CARTELLO_INTERNAL
        CommandGroup(after: .appInfo) {
          Button(library.reviewingUpdate ? "Show Update…" : "Check for Updates…") {
            updates.check(in: library)
          }
          .disabled(
            !updates.enabled
              || (!library.reviewingUpdate && (!library.canUpdate || updates.checking)))
        }
      #endif
      CommandGroup(after: .sidebar) {
        Menu("Library Item Size") {
          LibrarySizePicker().pickerStyle(.inline).labelsHidden()
        }
      }
      CommandGroup(replacing: .newItem) {
        Button("Open and Play…") { library.choose(play: true) }.keyboardShortcut("o")
          .disabled(library.playing != nil || library.reviewingUpdate)
        Button("Add Games…") { library.choose() }.keyboardShortcut(
          "o", modifiers: [.command, .shift]
        ).disabled(library.reviewingUpdate)
        Button("Add Folder…") { library.choose(folder: true) }.keyboardShortcut(
          "o", modifiers: [.command, .option]
        ).disabled(library.reviewingUpdate)
        Button("Import Previous Data…") { library.choosePreviousData() }
          .disabled(
            library.playing != nil || library.importing || library.migrating
              || library.reviewingUpdate)
      }
      CommandMenu("Game") {
        Button("Show Game") { library.showGame() }.disabled(library.playing == nil)
        Button("Show Screenshots") { GameScreenshots.show() }
        Button("Copy Graphics Details") { library.copyGraphicsDetails() }
          .disabled(library.progress.active == nil && library.progress.failure == nil)
        Group {
          Button("Pause or Resume") { library.send(.pause) }.keyboardShortcut("p")
          Button("Save State") { library.send(.save) }.keyboardShortcut("s")
          Button("Load State") { library.send(.load) }.keyboardShortcut("l")
        }.disabled(!library.ready || library.stopping)
        Button("Retry Failed Saves") { library.send(.retrySaves) }
          .disabled(!library.ready || !library.progress.pendingSaves || library.stopping)
        Button("Stop Game") { library.stop() }.disabled(library.playing == nil || library.stopping)
        Divider()
        ForEach(Array(SectionID.allCases.enumerated()), id: \.offset) { i, section in
          Button(section.rawValue) { library.section = section }
            .keyboardShortcut(KeyEquivalent(Character(String(i + 1))))
        }
      }
    }
    Settings {
      Preferences(library: library).background(WindowMonitor())
        #if !CARTELLO_INTERNAL
          .environment(updates)
        #endif
    }
    .windowResizability(.contentSize)
    .initialSize(width: Preferences.idealSize.width, height: Preferences.idealSize.height)
  }
}

struct LibrarySizePicker: View {
  @AppStorage(LibraryItemSize.preference) private var size = LibraryItemSize.automatic

  var body: some View {
    Picker("Item Size", selection: $size) {
      ForEach(LibraryItemSize.allCases, id: \.self) { size in
        Text(size.title).tag(size)
      }
    }
  }
}

struct LibraryWindow: View {
  #if !CARTELLO_INTERNAL
    @Environment(SoftwareUpdates.self) private var updates
  #endif
  @Bindable var library: Library
  @State private var dropActive = false
  @AppStorage("listView") private var list = false
  @AppStorage(LibraryItemSize.preference) private var itemSize = LibraryItemSize.automatic
  @AppStorage(CoverPreferences.downloads) private var automaticCovers = false
  @State private var coverVersions: [URL: Int] = [:]
  @State private var resetVersion = 0

  private struct CoverScan: Equatable {
    let games: [URL]
    let reset: Int
  }

  private var scan: CoverScan {
    let enabled =
      automaticCovers && ProcessInfo.processInfo.environment["CARTELLO_TEST_DATA"] == nil
    return CoverScan(
      games: enabled ? library.games.map(\.url) : [], reset: resetVersion)
  }

  var body: some View {
    let scan = self.scan
    NavigationSplitView {
      List(selection: $library.section) {
        Section("Library") {
          ForEach(SectionID.allCases.dropLast()) { item in
            Label(item.rawValue, systemImage: item.symbol)
              .badge(item == .all ? library.games.count : 0)
              .tag(item)
          }
        }
        Section("Play") {
          Label("Controllers", systemImage: "gamecontroller.fill")
            .tag(SectionID.controllers)
        }
      }
      .navigationSplitViewColumnWidth(min: 170, ideal: 214, max: 260)
      .safeAreaInset(edge: .bottom) {
        HStack(spacing: 8) {
          Image(systemName: library.pads.count == 0 ? "keyboard" : "gamecontroller.fill")
          Text(library.pads.count == 0 ? "Keyboard" : "\(library.pads.count) connected")
          Spacer()
          SettingsLink { Image(systemName: "gearshape") }.accessibilityLabel("Settings").help(
            "Settings")
        }
        .font(.callout).foregroundStyle(.secondary).buttonStyle(.plain).padding(14)
      }
      .navigationTitle("Cartello")
    } detail: {
      Group {
        if library.section == .controllers {
          ControllersView(library: library)
        } else {
          collection
            .searchable(text: $library.query, prompt: "Search games")
            .toolbar {
              if library.importing {
                ProgressView("Reading games").labelsHidden().controlSize(.small)
                Button("Cancel Import", systemImage: "xmark.circle") { library.cancelImports() }
                  .help("Cancel import")
              }
              if !library.games.isEmpty {
                Picker("View", selection: $list) {
                  Label("Grid", systemImage: "square.grid.2x2").tag(false)
                  Label("List", systemImage: "list.bullet").tag(true)
                }.pickerStyle(.segmented).help("Library layout")
                Menu("Item Size", systemImage: "slider.horizontal.3") {
                  LibrarySizePicker().pickerStyle(.inline)
                }
                .help("Item size (\(itemSize.title))")
                .accessibilityValue(itemSize.title)
              }
              Menu("Add", systemImage: "plus") {
                Button("Add Games…") { library.choose() }
                Button("Add Folder…") { library.choose(folder: true) }
              }.help("Add games or a folder")
            }
        }
      }
      .frame(minWidth: 300)
      .navigationTitle(library.section.rawValue)
      .safeAreaInset(edge: .bottom, spacing: 0) {
        if let game = library.playing {
          PlaybackBar(library: library, game: game)
        }
        #if !CARTELLO_INTERNAL
          if let version = updates.available, library.canUpdate, !updates.checking {
            UpdateNotice(library: library, updates: updates, version: version)
          }
        #endif
      }
      .overlay {
        if dropActive {
          RoundedRectangle(cornerRadius: 22).strokeBorder(
            Color.accentColor, style: StrokeStyle(lineWidth: 3, dash: [8])
          )
          .background(.tint.opacity(0.12)).padding(10).allowsHitTesting(false)
        }
      }
      .dropDestination(for: URL.self) { urls, _ in
        library.add(urls)
        return !urls.isEmpty
      } isTargeted: {
        dropActive = $0
      }
    }
    .task(priority: .utility) {
      guard ProcessInfo.processInfo.environment["CARTELLO_TEST_DATA"] == nil else { return }
      UserDefaults.standard.removeObject(forKey: "libretroBoxartFolder")
      await CoverArt.shared.clearPreviousDownloads()
    }
    // One queue covers the whole library, including offscreen games. Filtering and
    // switching between grid and list leave the active transfer alone.
    .task(id: scan, priority: .utility) {
      guard !scan.games.isEmpty else { return }
      let monitor = NWPathMonitor()
      defer { monitor.cancel() }
      var wasOnline = false
      for await path in monitor {
        guard !Task.isCancelled else { return }
        let online = path.status == .satisfied && !path.isConstrained
        if online && !wasOnline { await findCovers(scan.games) }
        wasOnline = online
      }
    }
  }

  private func findCovers(_ games: [URL]) async {
    for game in games {
      guard !Task.isCancelled else { return }
      do {
        let changed = try await CoverArt.shared.fetch(game)
        if changed.isEmpty { continue }
        for url in changed { coverVersions[url, default: 0] += 1 }
      } catch let error as URLError where error.code == .notConnectedToInternet {
        return
      } catch {
        // An unavailable image must never interrupt import or play.
      }
      try? await Task.sleep(for: .milliseconds(350))
    }
  }

  private func updateCover(for game: URL, with image: URL?) {
    Task {
      do {
        if let image {
          try await CoverArt.shared.choose(image, for: game)
        } else {
          try await CoverArt.shared.reset(game)
          resetVersion += 1
        }
        coverVersions[game, default: 0] += 1
      } catch {
        library.error = "Couldn’t update the cover. " + error.localizedDescription
      }
    }
  }

  @ViewBuilder private var collection: some View {
    let games = library.results
    if library.games.isEmpty && library.section == .all {
      Welcome(library: library, dropActive: dropActive)
    } else if games.isEmpty {
      if !library.query.isEmpty {
        ContentUnavailableView.search(text: library.query)
      } else if library.section == .favorites {
        ContentUnavailableView(
          "No Favorites", systemImage: "heart",
          description: Text("Click the heart on a game to keep it here."))
      } else {
        ContentUnavailableView(
          "No Recent Games", systemImage: "clock",
          description: Text("Games appear here after you play them."))
      }
    } else {
      GeometryReader { proxy in
        let layout = LibraryLayout(viewport: proxy.size, size: itemSize, list: list)
        let column = GridItem(.flexible(minimum: 0), spacing: layout.gap, alignment: .top)
        ScrollView {
          LazyVGrid(
            columns: Array(repeating: column, count: layout.columns), spacing: layout.rowGap
          ) {
            ForEach(games) { game in
              GameTile(
                library: library, game: game, metrics: layout,
                version: coverVersions[game.url, default: 0]
              ) { image in
                updateCover(for: game.url, with: image)
              }
            }
          }
          .frame(maxWidth: layout.maxWidth)
          .padding(layout.inset)
          .frame(maxWidth: .infinity)
        }
      }
    }
  }
}

struct PlaybackBar: View {
  let library: Library
  let game: Game

  var body: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 12) {
        status.frame(minWidth: 110, idealWidth: 166, maxWidth: .infinity, alignment: .leading)
        renderer
        commands.labelStyle(.iconOnly)
        Button("Show Game") { library.showGame() }
        stop
      }
      HStack(spacing: 10) {
        status
        Spacer(minLength: 0)
        Menu("Game controls", systemImage: "ellipsis.circle") {
          Button("Show Game") { library.showGame() }
          commands
          if library.progress.active != nil {
            Divider()
            renderer
            Button("Show Screenshots") { GameScreenshots.show() }
            Button("Copy Graphics Details") { library.copyGraphicsDetails() }
          }
        }
        .labelStyle(.iconOnly).fixedSize().help("Game controls")
        stop.fixedSize()
      }
    }
    .disabled(library.stopping).padding(12).background(.bar)
  }

  private var status: some View {
    HStack(spacing: 8) {
      if !library.ready || library.stopping {
        ProgressView().controlSize(.small)
      } else {
        Image(systemName: "play.fill").foregroundStyle(Color.accentColor)
      }
      VStack(alignment: .leading) {
        Text(library.stopping ? "Stopping" : library.ready ? "Now Playing" : "Starting")
          .font(.caption).foregroundStyle(.secondary)
        Text(game.name).fontWeight(.medium).truncationMode(.middle).help(game.name)
      }.lineLimit(1)
    }
  }

  @ViewBuilder private var renderer: some View {
    if let active = library.progress.active {
      Label(active.name, systemImage: "display")
        .font(.caption).foregroundStyle(.secondary).help(library.progress.details)
    }
  }

  private var commands: some View {
    Group {
      Button("Pause or Resume", systemImage: "playpause.fill") { library.send(.pause) }
        .help("Pause or resume")
      Button("Save State", systemImage: "square.and.arrow.down") { library.send(.save) }
        .help("Save state")
      Button("Load State", systemImage: "square.and.arrow.up") { library.send(.load) }
        .help("Load state")
    }.disabled(!library.ready)
  }

  private var stop: some View {
    Button("Stop", systemImage: "stop.fill") { library.stop() }
  }
}

struct Welcome: View {
  let library: Library
  let dropActive: Bool

  private var inserting: Bool { dropActive || library.importing }

  private var title: String {
    if dropActive { return "Drop to add games" }
    return library.importing ? "Looking for games…" : "Add your first game"
  }

  var body: some View {
    GeometryReader { proxy in
      let compact = proxy.size.width < 490 || proxy.size.height < 470
      ScrollView {
        VStack(spacing: 0) {
          LibraryBanner(targeted: inserting)
            .frame(height: min(320, proxy.size.width * 0.36, max(116, proxy.size.height * 0.48)))
            .padding(.bottom, compact ? 16 : 34)
          Text(title)
            .font(.system(compact ? .title : .largeTitle, design: .rounded, weight: .bold))
          Text(
            inserting
              ? "Your files stay in their original folders."
              : "Drag Nintendo 64 ROMs or a folder here."
          )
          .font(.title3).foregroundStyle(.secondary)
          .padding(.top, 8)
          ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) { importButtons }
            VStack(spacing: 8) { importButtons }
          }
          .controlSize(compact ? .regular : .large)
          .padding(.top, compact ? 14 : 23)
          Text(Game.types.joined(separator: compact ? " · " : "   ·   ").uppercased())
            .font(.caption.monospaced().weight(.medium)).foregroundStyle(.secondary)
            .padding(.top, compact ? 12 : 20)
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: 1000)
        .padding(.horizontal, compact ? 14 : 28).padding(.vertical, compact ? 14 : 24)
        .frame(maxWidth: .infinity, minHeight: proxy.size.height)
      }
    }
  }

  @ViewBuilder private var importButtons: some View {
    Button("Add Games…", systemImage: "plus") { library.choose() }.buttonStyle(.glassProminent)
    Button("Add Folder…", systemImage: "folder.badge.plus") { library.choose(folder: true) }
      .buttonStyle(.glass)
  }
}

private struct GameTile: View {
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  let library: Library
  let game: Game
  let metrics: LibraryLayout
  let version: Int
  let updateCover: (URL?) -> Void
  @State private var hovering = false
  @State private var cover: GameCover?
  @ScaledMetric(relativeTo: .headline) private var titleSize = 13.0
  @ScaledMetric(relativeTo: .caption) private var captionSize = 10.0

  private var list: Bool { metrics.list }
  private var scale: CGFloat { metrics.scale }
  private var textScale: CGFloat { metrics.textScale }

  var body: some View {
    let layout =
      list
      ? AnyLayout(HStackLayout(spacing: 14 * scale))
      : AnyLayout(VStackLayout(alignment: .leading, spacing: 10 * scale))
    HStack(spacing: 0) {
      Button {
        library.launch(game)
      } label: {
        layout {
          thumbnail
          caption
        }
        .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
      }
      .buttonStyle(.plain).help("Play \(game.name)").disabled(library.playing != nil)
      .accessibilityLabel("Play \(game.name)")
      .accessibilityValue(game.favorite ? "Favorite, \(game.format)" : game.format)
      .accessibilityAction(named: "Cheats") {
        if library.playing == nil { library.cheatGame = game }
      }
      .accessibilityAction(named: "Locate Game") { library.locate(game) }
      .accessibilityAction(named: "Change Cover") { chooseCover() }
      .onHover { hovering = $0 }.animation(
        reduceMotion ? nil : .easeOut(duration: 0.15), value: hovering)
      if list { heart }
    }
    .overlay(alignment: .bottomTrailing) { if !list { heart.padding(.bottom, 7 * textScale) } }
    .task(id: version) {
      let image = await CoverArt.shared.thumbnail(for: game.url)
      if !Task.isCancelled { cover = image }
    }
    .contextMenu { actions }
  }

  private var thumbnail: some View {
    ZStack {
      if let cover {
        Color.primary.opacity(0.06).overlay {
          Image(decorative: cover.image, scale: 1).resizable().interpolation(.high)
            .scaledToFit()
        }
      } else {
        CartridgePlaceholder()
      }
      if hovering && cover != nil {
        Image(systemName: "play.fill").font(.system(size: (list ? 12 : 22) * scale))
          .padding((list ? 6 : 14) * scale).foregroundStyle(.white).background(
            .black.opacity(0.6), in: Circle())
      }
    }.aspectRatio(1.45, contentMode: .fit).frame(width: list ? metrics.thumbnailWidth : nil)
      .clipShape(.rect(cornerRadius: (list ? 9 : 16) * scale))
  }

  @ViewBuilder private var actions: some View {
    Button("Play") { library.launch(game) }.disabled(library.playing != nil)
    Button("Cheats…", systemImage: "wand.and.stars") { library.cheatGame = game }.disabled(
      library.playing != nil)
    Button(game.favorite ? "Remove from Favorites" : "Add to Favorites") {
      library.favorite(game)
    }
    Divider()
    if let cover {
      Text(cover.detail)
    }
    Button("Change Cover…", systemImage: "photo") { chooseCover() }
    if cover?.source == .custom {
      Button("Reset Cover", systemImage: "arrow.counterclockwise") { updateCover(nil) }
    }
    Divider()
    Button("Locate Game…") { library.locate(game) }.disabled(library.playing != nil)
    Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([game.url]) }
    Divider()
    Button("Remove from Library") { library.remove(game) }.disabled(
      library.playing?.id == game.id)
  }

  private var caption: some View {
    VStack(alignment: .leading, spacing: 4 * textScale) {
      Text(game.name)
        .font(.system(size: (titleSize * textScale).rounded(), weight: .semibold))
        .lineLimit(2).truncationMode(.middle)
      HStack {
        Text(game.format).fixedSize()
        if let date = game.lastPlayed {
          ViewThatFits(in: .horizontal) {
            Text(date, format: .relative(presentation: .named)).fixedSize()
            Text(date, format: .relative(presentation: .numeric, unitsStyle: .abbreviated))
          }
        }
      }
      .font(.system(size: (captionSize * max(1, textScale)).rounded()))
      .foregroundStyle(.secondary).lineLimit(1)
    }.padding(.trailing, list ? 0 : 28 * textScale)
  }

  private func chooseCover() {
    let panel = NSOpenPanel()
    panel.message = "Choose a cover for \(game.name)."
    panel.prompt = "Use Cover"
    panel.canChooseDirectories = false
    panel.allowsMultipleSelection = false
    panel.allowedContentTypes = [.png, .jpeg, .heic, .webP, .tiff]
    panel.begin { response in
      if response == .OK, let selection = panel.url { updateCover(selection) }
    }
  }

  private var heart: some View {
    Button {
      library.favorite(game)
    } label: {
      Image(systemName: game.favorite ? "heart.fill" : "heart")
        .font(.system(size: (titleSize * textScale).rounded()))
        .foregroundStyle(game.favorite ? Color.pink : .secondary)
        .frame(minWidth: 24 * textScale, minHeight: 24 * textScale)
        .contentShape(Rectangle())
    }.buttonStyle(.plain)
      .accessibilityLabel(
        game.favorite ? "Remove \(game.name) from Favorites" : "Add \(game.name) to Favorites"
      )
      .help(game.favorite ? "Remove from Favorites" : "Add to Favorites")
  }
}
