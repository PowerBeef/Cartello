import GameController
import SwiftUI

@main
struct Gopher64: App {
  @State private var library = Library()

  var body: some Scene {
    Window("Gopher64", id: "library") {
      LibraryWindow(library: library)
        .frame(minWidth: 800, minHeight: 520)
        .onOpenURL { url in library.add([url], play: true) }
        .onAppear { library.pads.start() }
        .alert(
          "Gopher64",
          isPresented: Binding(
            get: { library.error != nil }, set: { if !$0 { library.error = nil } }
          )
        ) {
          if library.stopping {
            Button("Force Stop", role: .destructive) { library.forceStop() }
            Button("Wait", role: .cancel) { library.dismissError() }
          } else {
            Button("OK") { library.dismissError() }
          }
        } message: {
          Text(library.error ?? "")
        }
    }
    .defaultSize(width: 1040, height: 670)
    .commands {
      SidebarCommands()
      CommandGroup(replacing: .newItem) {
        Button("Open and Play…") { library.choose(play: true) }.keyboardShortcut("o")
          .disabled(library.playing != nil)
        Button("Add Games…") { library.choose() }.keyboardShortcut(
          "o", modifiers: [.command, .shift])
        Button("Add Folder…") { library.choose(folder: true) }.keyboardShortcut(
          "o", modifiers: [.command, .option])
      }
      CommandMenu("Game") {
        Button("Show Game") { library.showGame() }.disabled(library.playing == nil)
        Button("Copy Graphics Details") { library.copyGraphicsDetails() }
          .disabled(library.progress.active == nil && library.progress.failure == nil)
        Group {
          Button("Pause or Resume") { library.send(.pause) }.keyboardShortcut("p")
          Button("Save State") { library.send(.save) }.keyboardShortcut("s")
          Button("Load State") { library.send(.load) }.keyboardShortcut("l")
        }.disabled(!library.ready || library.stopping)
        Button("Stop Game") { library.stop() }.disabled(library.playing == nil || library.stopping)
        Divider()
        ForEach(Array(SectionID.allCases.enumerated()), id: \.offset) { i, section in
          Button(section.rawValue) { library.section = section }
            .keyboardShortcut(KeyEquivalent(Character(String(i + 1))))
        }
      }
    }
    Settings { Preferences(library: library) }
  }
}

struct LibraryWindow: View {
  @Bindable var library: Library
  @State private var dropActive = false
  @AppStorage("listView") private var list = false

  var body: some View {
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
      .navigationSplitViewColumnWidth(min: 185, ideal: 214, max: 280)
      .safeAreaInset(edge: .bottom) {
        HStack(spacing: 8) {
          Image(systemName: library.pads.count == 0 ? "keyboard" : "gamecontroller.fill")
          Text(library.pads.count == 0 ? "Keyboard" : "\(library.pads.count) connected")
          Spacer()
          SettingsLink { Image(systemName: "gearshape") }.help("Settings")
        }
        .font(.callout).foregroundStyle(.secondary).buttonStyle(.plain).padding(17)
      }
      .navigationTitle("Gopher64")
    } detail: {
      Group {
        if library.section == .controllers {
          ControllersView(library: library)
        } else {
          collection
            .searchable(text: $library.query, prompt: "Search games")
            .toolbar {
              if library.importing { ProgressView().controlSize(.small) }
              if !library.games.isEmpty {
                Picker("View", selection: $list) {
                  Label("Grid", systemImage: "square.grid.2x2").tag(false)
                  Label("List", systemImage: "list.bullet").tag(true)
                }.pickerStyle(.segmented).help("Library layout")
              }
              Menu("Add", systemImage: "plus") {
                Button("Add Games…") { library.choose() }
                Button("Add Folder…") { library.choose(folder: true) }
              }.help("Add games or a folder")
            }
        }
      }
      .navigationTitle(library.section.rawValue)
      .safeAreaInset(edge: .bottom, spacing: 0) {
        if let game = library.playing {
          HStack(spacing: 14) {
            if !library.ready || library.stopping {
              ProgressView().controlSize(.small)
            } else {
              Image(systemName: "play.fill").foregroundStyle(Color.accentColor)
            }
            VStack(alignment: .leading) {
              Text(library.stopping ? "Stopping" : library.ready ? "Now Playing" : "Starting")
                .font(.caption).foregroundStyle(.secondary)
              Text(game.name).fontWeight(.medium).lineLimit(1)
            }
            Spacer()
            if let active = library.progress.active {
              Label(active.name, systemImage: "display")
                .font(.caption).foregroundStyle(.secondary).help(library.progress.details)
            }
            Group {
              Button("Pause or Resume", systemImage: "playpause.fill") { library.send(.pause) }
                .help("Pause or resume")
              Button("Save State", systemImage: "square.and.arrow.down") { library.send(.save) }
                .help("Save state")
              Button("Load State", systemImage: "square.and.arrow.up") { library.send(.load) }
                .help("Load state")
            }.labelStyle(.iconOnly).disabled(!library.ready)
            Button("Show Game") { library.showGame() }
            Button("Stop", systemImage: "stop.fill") { library.stop() }
          }.disabled(library.stopping).padding().background(.bar)
        }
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
  }

  @ViewBuilder private var collection: some View {
    let games = library.results
    if library.games.isEmpty && library.section == .all {
      Welcome(library: library)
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
      ScrollView {
        LazyVGrid(
          columns: list
            ? [GridItem(.flexible())] : [GridItem(.adaptive(minimum: 180), spacing: 20)],
          spacing: list ? 10 : 24
        ) {
          ForEach(games) { game in
            GameTile(library: library, game: game, list: list)
          }
        }.padding(26)
      }
    }
  }
}

struct Welcome: View {
  let library: Library

  var body: some View {
    GeometryReader { proxy in
      ScrollView {
        VStack(spacing: 0) {
          ZStack {
            Landscape()
            Cartridge().frame(width: min(proxy.size.width * 0.26, 218))
              .rotationEffect(.degrees(-11))
              .shadow(color: .black.opacity(0.4), radius: 16, y: 14)
              .offset(y: -4)
          }
          .frame(height: min(306, max(202, proxy.size.height * 0.47)))
          .clipShape(.rect(cornerRadius: 24))
          .padding(.horizontal, 28).padding(.top, 20)
          Spacer(minLength: 26)
          Text("Add your first game")
            .font(.system(size: 29, weight: .bold, design: .rounded))
          Text("Drop a Nintendo 64 ROM or folder here to start your library.")
            .font(.title3).foregroundStyle(.secondary).padding(.top, 8)
          HStack(spacing: 12) {
            Button("Add Games…", systemImage: "plus") { library.choose() }.buttonStyle(
              .glassProminent)
            Button("Add Folder…", systemImage: "folder.badge.plus") { library.choose(folder: true) }
              .buttonStyle(.glass)
          }.controlSize(.large).padding(.top, 23)
          Text("Z64   ·   N64   ·   V64   ·   BIN   ·   ZIP   ·   7Z")
            .font(.caption.monospaced().weight(.medium)).foregroundStyle(.secondary).padding(
              .top, 20)
          Spacer(minLength: 24)
        }.frame(minHeight: proxy.size.height)
      }
    }
  }
}

private struct GameTile: View {
  let library: Library
  let game: Game
  let list: Bool
  @State private var hovering = false
  @State private var cover: CGImage?
  private var hue: Double {
    Double(game.name.utf8.reduce(0) { ($0 * 31 + Int($1)) % 360 }) / 360
  }
  var body: some View {
    let layout =
      list
      ? AnyLayout(HStackLayout(spacing: 14))
      : AnyLayout(VStackLayout(alignment: .leading, spacing: 10))
    HStack(spacing: 0) {
      Button {
        library.launch(game)
      } label: {
        layout {
          ZStack {
            LinearGradient(
              colors: [
                Color(hue: hue, saturation: 0.56, brightness: 0.78),
                Color(
                  hue: hue + 0.07 > 1 ? hue - 0.93 : hue + 0.07, saturation: 0.7, brightness: 0.25),
              ],
              startPoint: .topLeading, endPoint: .bottomTrailing)
            Cartridge(hue: hue).padding(list ? 9 : 27)
              .rotationEffect(.degrees(hovering ? 0 : -8))
              .shadow(color: .black.opacity(0.28), radius: list ? 3 : 7, y: 5)
            if let cover {
              Color.clear.overlay {
                Image(decorative: cover, scale: 1).resizable().scaledToFill()
              }
            }
            if hovering {
              Image(systemName: "play.fill").font(list ? .callout : .title)
                .padding(list ? 6 : 14).foregroundStyle(.white).background(
                  .black.opacity(0.6), in: Circle())
            }
          }.aspectRatio(1.45, contentMode: .fit).frame(width: list ? 80 : nil)
            .clipShape(.rect(cornerRadius: list ? 9 : 16))
          VStack(alignment: .leading, spacing: 4) {
            Text(game.name).font(.headline).lineLimit(1)
            HStack {
              Text(game.format)
              if let date = game.lastPlayed { Text(date, format: .relative(presentation: .named)) }
            }.font(.caption).foregroundStyle(.secondary)
          }.padding(.trailing, list ? 0 : 28)
        }
        .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
      }
      .buttonStyle(.plain).help("Play \(game.name)").disabled(library.playing != nil)
      .onHover { hovering = $0 }.animation(.easeOut(duration: 0.15), value: hovering)
      if list { heart }
    }
    .overlay(alignment: .bottomTrailing) { if !list { heart.padding(.bottom, 7) } }
    .task(id: game.id) {
      let image = await CoverArt.shared.thumbnail(for: game.url)
      if !Task.isCancelled { cover = image }
    }
    .contextMenu {
      Button("Play") { library.launch(game) }.disabled(library.playing != nil)
      Button(game.favorite ? "Remove from Favorites" : "Add to Favorites") {
        library.favorite(game)
      }
      Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([game.url]) }
      Divider()
      Button("Remove from Library") { library.remove(game) }.disabled(
        library.playing?.id == game.id)
    }
  }
  private var heart: some View {
    Button {
      library.favorite(game)
    } label: {
      Image(systemName: game.favorite ? "heart.fill" : "heart")
        .foregroundStyle(game.favorite ? Color.pink : .secondary).padding(4)
    }.buttonStyle(.plain).help(game.favorite ? "Remove from Favorites" : "Add to Favorites")
  }
}
