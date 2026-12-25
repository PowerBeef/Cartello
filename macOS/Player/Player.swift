import AppKit
import CoreHaptics
import GameController
import SwiftUI

// SDL runs its Cocoa event pump on this process's main thread. Keeping the
// player separate lets SwiftUI continue handling library and settings events.
@main @MainActor
final class Player: NSObject {
  static let shared = Player()
  let pads = GamePads()
  var settings = PlaySettings()
  private var mappers = [PadMapper?](repeating: nil, count: 4)
  private var windowFit: WindowFit?
  var title = ""
  let testing = ProcessInfo.processInfo.environment["CARTELLO_TEST_DATA"] != nil
  #if CARTELLO_PROFILE
    // A trace is a little-endian N64 pad word per emulated VI. Keep playback
    // independent of host input, wall time and the game's polling frequency.
    private var testField = 0
    private let checkpoint = Int(
      ProcessInfo.processInfo.environment["CARTELLO_PROFILE_CHECKPOINT"] ?? "")
    private let trace: Data = {
      guard let root = ProcessInfo.processInfo.environment["CARTELLO_TEST_DATA"] else {
        return Data()
      }
      return (try? Data(contentsOf: URL(filePath: root).appending(path: "pad.bin"))) ?? Data()
    }()
  #endif
  var ready = false
  var pending: GameCommand?
  private var motors: [Int: Motor] = [:]

  static func main() {
    guard let renderer = Renderer.parse(CommandLine.arguments),
      let options = try? JSONDecoder().decode(
        PlaySettings.self, from: Data(CommandLine.arguments[2].utf8))
    else { exit(2) }
    guard renderer.available else {
      FileHandle.standardOutput.write(Data("CARTELLO_V1 ERROR driver\n".utf8))
      exit(20)
    }
    // Also protect direct helper invocations by configuring the fresh process
    // before Rust starts any worker threads or loads SDL.
    let inherited = ProcessInfo.processInfo.environment
    let clean = renderer.environment(inherited)
    for key in inherited.keys where clean[key] == nil { unsetenv(key) }
    for (key, value) in clean where inherited[key] != value { setenv(key, value, 1) }
    guard
      let resource = try? GameResource.receive(
        path: CommandLine.arguments[1],
        length: inherited[GameResource.lengthKey], input: .standardInput)
    else {
      FileHandle.standardOutput.write(Data("CARTELLO_V1 ERROR access\n".utf8))
      exit(1)
    }
    let path = resource.path
    shared.title = URL(filePath: path).deletingPathExtension().lastPathComponent
    shared.settings = options
    // EOF means the library closed the session. Let the core flush saves.
    _ = fcntl(STDIN_FILENO, F_SETFL, O_NONBLOCK)
    let status = cartello_play_v3(
      path, CommandLine.arguments[2], renderer.driverID,
      { port in
        MainActor.assumeIsolated { Player.shared.read(Int(port)) }
      },
      { port, on in
        MainActor.assumeIsolated { Player.shared.rumble(Int(port), on: on != 0) }
      },
      { status in
        let state = status?.pointee
        return MainActor.assumeIsolated { Player.shared.tick(state) }
      })
    withExtendedLifetime(resource) {}
    shared.pads.stop()
    for motor in shared.motors.values { motor.stop() }
    exit(status)
  }

  func read(_ port: Int) -> UInt32 {
    #if CARTELLO_PROFILE
      if testing && port == 0 && testField < trace.count / 4 {
        return trace.withUnsafeBytes {
          UInt32(littleEndian: $0.loadUnaligned(fromByteOffset: 4 * testField, as: UInt32.self))
        }
      }
    #endif
    guard !testing, ready, NSApp.isActive, let mapper = mappers[port] else {
      return 0
    }
    guard overlay == nil else { return 0 }
    return menuPads[port].gameplay(mapper.read())
  }

  func rumble(_ port: Int, on: Bool) {
    guard settings.rumble, mappers[port]?.layout.rumbleEnabled != false, on else {
      motors[port]?.stop()
      return
    }
    if motors[port] == nil, let pad = pads.ports[port] { motors[port] = Motor(pad) }
    motors[port]?.start()
  }

  @objc func performCommand(_ item: NSMenuItem) { pending = GameCommand(rawValue: UInt8(item.tag)) }

  private weak var gameWindow: NSWindow?
  private var overlay: NSHostingView<PauseView>?
  private var menu: PauseMenu? { overlay?.rootView.menu }
  private var menuPads = [MenuPad](repeating: MenuPad(), count: 4)
  private var menuPort: Int?

  private func updateHints(_ model: PauseMenu) {
    guard let port = menuPort, let layout = mappers[port]?.layout else {
      model.usingPad = false
      return
    }
    let source = pads.devices[port]?.source
    func icon(_ action: PadAction, fallback: String) -> String {
      guard let symbol = layout[action].first?.glyph(source),
        NSImage(systemSymbolName: symbol, accessibilityDescription: nil) != nil
      else { return fallback }
      return symbol
    }
    model.usingPad = true
    model.chooseIcon = icon(.a, fallback: "a.circle")
    model.backIcon = icon(.b, fallback: "b.circle")
  }

  private func resetMenuPads() {
    for port in mappers.indices {
      menuPads[port].reset(holding: mappers[port]?.read() ?? 0)
    }
  }

  private func showMenu(_ state: CartelloMenuState) {
    guard overlay == nil, let content = gameWindow?.contentView else { return }
    let identifier = state.cheat_id.map { String(cString: $0) } ?? ""
    let model = PauseMenu(title: title, rumble: settings.rumble) {
      try CheatBook(identifier: identifier)
    }
    updateHints(model)
    let view = NSHostingView(rootView: PauseView(menu: model))
    view.sizingOptions = []
    view.frame = content.bounds
    view.autoresizingMask = [.width, .height]
    view.wantsLayer = true
    content.addSubview(view, positioned: .above, relativeTo: nil)
    overlay = view
    resetMenuPads()
    for motor in motors.values { motor.stop() }
  }

  private func hideMenu() {
    guard let overlay else { return }
    settings.rumble = overlay.rootView.menu.rumble
    overlay.removeFromSuperview()
    self.overlay = nil
    resetMenuPads()
  }

  private func capture() {
    guard let menu else { return }
    let received = cartello_capture { rgba, width, height in
      guard let rgba else { return }
      let pixels = Data(bytes: rgba, count: Int(width) * Int(height) * 4)
      MainActor.assumeIsolated {
        let player = Player.shared
        do {
          _ = try GameScreenshots.save(
            pixels, width: Int(width), height: Int(height), title: player.title,
            widescreen: player.settings.widescreen)
          player.menu?.notify("Saved PNG · Game → Show Screenshots")
        } catch {
          player.menu?.notify("Couldn’t save the screenshot.", failed: true)
        }
      }
    }
    if !received { menu.notify("No game image yet. Resume and try again.", failed: true) }
  }

  private func handleMenu(_ state: CartelloMenuState?) {
    if let state {
      showMenu(state)
      if let menu {
        menu.updateSlot(Int(state.slot), modified: state.modified, result: state.result)
        menu.volume = Int((state.volume * 100).rounded())
        menu.fastForward = state.fast_forward
        menu.frameRate = state.frame_rate
        if let key = MenuInput(rawValue: state.key) {
          menuPort = nil
          menu.usingPad = false
          menu.handle(key)
        }
      }
    } else {
      hideMenu()
    }

    if !testing && NSApp.isActive {
      let now = ProcessInfo.processInfo.systemUptime
      for port in mappers.indices {
        guard let mapper = mappers[port],
          let input = menuPads[port].sample(mapper.read(), menu: state != nil, now: now)
        else { continue }
        menuPort = port
        if let menu {
          updateHints(menu)
          menu.handle(input)
        } else if input == .toggle && pending == nil {
          pending = .pause
        }
        break
      }
    }
    if let menu {
      if pending == nil { pending = menu.pending }
      menu.pending = nil
      settings.rumble = menu.rumble
    }
    if pending == .capture {
      capture()
      pending = nil
    }
    if pending == .pause || pending == .stop {
      hideMenu()
    }
  }

  @objc private func showScreenshots() { GameScreenshots.show() }

  func tick(_ state: CartelloMenuState?) -> Int32 {
    #if CARTELLO_PROFILE
      if testing { testField += 1 }
    #endif
    if !ready {
      ready = true
      pads.reserveKeyboard = settings.keyboardOnly
      pads.onConnect = { [weak self] port, device in
        guard let self else { return }
        mappers[port] = PadMapper(settings.layout(for: device, port: port), source: device.source)
      }
      pads.onDisconnect = { [weak self] port in
        self?.mappers[port] = nil
        self?.menuPads[port] = MenuPad()
        if self?.menuPort == port {
          self?.menuPort = nil
          self?.menu?.usingPad = false
        }
        self?.motors.removeValue(forKey: port)?.stop()
      }
      if !testing { pads.start() }
      let game = NSMenu(title: "Game")
      var actions: [(String, String, GameCommand)] = [
        ("Pause or Resume", "p", .pause), ("Save State", "s", .save),
        ("Load State", "l", .load), ("Fast Forward", "f", .fastForward),
        ("Show Frame Rate", "i", .frameRate), ("GameShark Button", "g", .cheatButton),
        ("Retry Failed Saves", "", .retrySaves),
      ]
      if settings.rewind { actions.append(("Rewind", "r", .rewind)) }
      actions.append(("Stop Game", "w", .stop))
      for (title, key, code) in actions {
        let item = game.addItem(
          withTitle: title, action: #selector(performCommand(_:)), keyEquivalent: key)
        item.target = self
        item.tag = Int(code.rawValue)
      }
      game.addItem(.separator())
      game.addItem(
        withTitle: "Show Screenshots", action: #selector(showScreenshots), keyEquivalent: ""
      ).target = self
      NSApp.mainMenu?.insertItem(NSMenuItem(), at: 1)
      NSApp.mainMenu?.item(at: 1)?.submenu = game
      if let window = NSApp.windows.first(where: { $0.isVisible }) {
        gameWindow = window
        window.title = title
        windowFit = WindowFit(window, preserveAspect: true)
      }
      if !testing { NSApp.activate() }
      FileHandle.standardOutput.write(Data("CARTELLO_READY\n".utf8))
    }
    var byte: UInt8 = 0
    switch Darwin.read(STDIN_FILENO, &byte, 1) {
    case 0: pending = .stop
    case 1: pending = GameCommand(rawValue: byte)
    default: break
    }
    #if CARTELLO_PROFILE
      if testing && pending != .stop, let checkpoint {
        if checkpoint == 0 && testField == 6 { pending = .load }
        if checkpoint > 0 && testField == checkpoint { pending = .save }
      }
    #endif
    handleMenu(state)
    defer { pending = nil }
    if pending == .pause || !NSApp.isActive {
      for motor in motors.values where motor.player != nil { motor.stop() }
    }
    return Int32(pending?.rawValue ?? 0)
  }
}

@MainActor
private final class Motor {
  let engine: CHHapticEngine
  var player: CHHapticAdvancedPatternPlayer?

  init?(_ controller: GCController) {
    guard let engine = controller.haptics?.createEngine(withLocality: .default) else { return nil }
    self.engine = engine
  }

  func start() {
    guard player == nil else { return }
    do {
      try engine.start()
      let event = CHHapticEvent(
        eventType: .hapticContinuous,
        parameters: [
          .init(parameterID: .hapticIntensity, value: 0.75),
          .init(parameterID: .hapticSharpness, value: 0.35),
        ], relativeTime: 0, duration: 1)
      let pattern = try CHHapticPattern(events: [event], parameters: [])
      let loop = try engine.makeAdvancedPlayer(with: pattern)
      loop.loopEnabled = true
      try loop.start(atTime: CHHapticTimeImmediate)
      player = loop
    } catch { stop() }
  }

  func stop() {
    try? player?.stop(atTime: CHHapticTimeImmediate)
    player = nil
  }
}
