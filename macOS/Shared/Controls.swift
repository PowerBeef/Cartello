import Foundation
import GameController
import Observation

// Matching user_event_codes in parallel-rdp/interface.cpp.
enum GameCommand: UInt8 {
  case save = 1
  case load, stop, fastForward, rewind, pause, frameRate
  case retrySaves = 8  // Handled by the Rust bridge before SDL.
  case capture = 9  // Handled locally by the player.
  case previousSlot, nextSlot, volumeDown, volumeUp
  case reloadCheats = 14  // Re-read this game's selections only at a pause boundary.
  case cheatButton = 15
}

struct PlaySettings: Codable, Equatable {
  // Keep the original preferences and Rust player wire format.
  private enum CodingKeys: String, CodingKey {
    case upscale, crt, vsync, widescreen, fullscreen
    case integerScaling = "integer_scaling"
    case ssaa, overclock, rewind, volume, players, deadzone, rumble, swapAB, keyboardOnly, layouts,
      controllerProfiles
  }

  var upscale = 2
  var crt = false
  var vsync = true
  var widescreen = false
  var fullscreen = true
  var integerScaling = false
  var ssaa = false
  var overclock = false
  var rewind = false
  var volume = 1.0
  var players = 1
  var deadzone = 10.0
  var rumble = true
  var swapAB = false
  var keyboardOnly = false
  private var layouts: [Int: PadLayout]?
  var controllerProfiles: [String: ProfileBank]?

  func hasPlayerLayout(_ port: Int) -> Bool {
    guard let saved = layouts?[port] else { return false }
    return saved != PadLayout()
  }

  subscript(player port: Int) -> PadLayout {
    get {
      if let saved = layouts?[port] { return saved }
      // Prior releases only had global dead zone and A/B preferences.
      var layout = PadLayout()
      layout.deadzone = deadzone
      if swapAB { layout.swapAB() }
      return layout
    }
    set {
      if layouts == nil { layouts = [:] }
      layouts?[port] = newValue
    }
  }

  mutating func resetGameplayAndDisplay() {
    let controls = self
    self = PlaySettings()
    players = controls.players
    deadzone = controls.deadzone
    rumble = controls.rumble
    swapAB = controls.swapAB
    keyboardOnly = controls.keyboardOnly
    layouts = controls.layouts
    controllerProfiles = controls.controllerProfiles
  }
}

// Wire format shared with src/ui/input_profile.rs. GameController's positive
// Y already points up. The emulator expects signed X and Y in bytes 2 and 3.
struct PadState {
  var x: Float = 0
  var y: Float = 0
  var buttons: UInt32 = 0

  func packed(deadzone: Double, sensitivity: Double = 100) -> UInt32 {
    let distance = (x * x + y * y).squareRoot()
    let cutoff = Float(min(max(deadzone, 0), 95) / 100)
    guard distance > cutoff else { return buttons }
    let gain = Float(min(150, max(50, sensitivity)) / 100)
    let radius = min(99, (distance - cutoff) * 85 / (1 - cutoff) * gain)
    func axis(_ a: Float) -> UInt32 {
      UInt32(UInt8(bitPattern: Int8(clamping: Int((a / distance * radius).rounded()))))
    }
    return buttons | (axis(x) << 16) | (axis(y) << 24)
  }
}

// Keep a connected player on the same port when another pad goes away.
func assignedPorts<ID: Hashable>(_ ports: [ID?], available: [ID], first: Int) -> [ID?] {
  var free = Set(available)
  var result = ports.enumerated().map { port, id -> ID? in
    guard port >= first, let id, free.remove(id) != nil else { return nil }
    return id
  }
  for id in available where free.remove(id) != nil {
    guard let i = result.indices.first(where: { $0 >= first && result[$0] == nil }) else { break }
    result[i] = id
  }
  return result
}

@MainActor @Observable
final class GamePads {
  private(set) var ports = [GCController?](repeating: nil, count: 4)
  private(set) var devices = [PadDevice?](repeating: nil, count: 4)
  private(set) var discoveryOrder: [PadDevice] = []
  private var observers: [NSObjectProtocol] = []
  // A new keyboard reservation changes the start port for the entire lineup.
  var reserveKeyboard = false { didSet { if !observers.isEmpty { refresh(reassign: true) } } }
  var onConnect: ((Int, PadDevice) -> Void)?
  var onDisconnect: ((Int) -> Void)?
  var count: Int { ports.compactMap { $0 }.count }

  func start() {
    guard observers.isEmpty else { return }
    let center = NotificationCenter.default
    for name in [Notification.Name.GCControllerDidConnect, .GCControllerDidDisconnect] {
      observers.append(
        center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
          MainActor.assumeIsolated { self?.refresh() }
        })
    }
    refresh()
  }

  func stop() {
    for observer in observers { NotificationCenter.default.removeObserver(observer) }
    observers.removeAll()
  }

  private func refresh(reassign: Bool = false) {
    let connected = GCController.controllers()
    attach(
      connected.compactMap { controller in
        guard let source = PadSource(controller) else { return nil }
        return (controller, source)
      }, reassign: reassign)
  }

  func attach(_ connected: [(GCController, PadSource)], reassign: Bool = false) {
    let current = reassign ? [GCController?](repeating: nil, count: ports.count) : ports
    let next = assignedPorts(current, available: connected.map(\.0), first: reserveKeyboard ? 1 : 0)
    var resolved = [PadDevice?](repeating: nil, count: ports.count)
    for i in next.indices {
      if let pad = next[i], let old = ports.firstIndex(of: pad) { resolved[i] = devices[old] }
    }
    for i in next.indices where resolved[i] == nil {
      guard let pad = next[i], let (_, source) = connected.first(where: { $0.0 === pad }) else {
        continue
      }
      let model = source.model
      let used = resolved.compactMap { $0?.model == model ? $0?.slot : nil }
      if let slot = next.indices.first(where: { !used.contains($0) }) {
        resolved[i] = PadDevice(source, slot: slot)
      }
    }
    for i in ports.indices where ports[i] !== next[i] {
      if ports[i] != nil { onDisconnect?(i) }
      if let device = resolved[i] { onConnect?(i, device) }
    }
    discoveryOrder = connected.compactMap { pad, _ in
      guard let index = next.firstIndex(of: pad) else { return nil }
      return resolved[index]
    }
    devices = resolved
    ports = next
  }
}
