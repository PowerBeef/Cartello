import Foundation
import GameController
import Observation

// Matching user_event_codes in parallel-rdp/interface.cpp.
enum GameCommand: UInt8 {
  case save = 1
  case load, stop, fastForward, rewind, pause, frameRate
}

struct PlaySettings: Codable, Equatable {
  // Keep the original preferences and Rust player wire format.
  private enum CodingKeys: String, CodingKey {
    case upscale, crt, vsync, widescreen, fullscreen
    case integerScaling = "integer_scaling"
    case ssaa, overclock, rewind, volume, players, deadzone, rumble, swapAB, keyboardOnly
  }

  var upscale = 2
  var crt = false
  var vsync = true
  var widescreen = false
  var fullscreen = false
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
}

// Wire format shared with src/ui/input_profile.rs. GameController's positive
// Y already points up. The emulator expects signed X and Y in bytes 2 and 3.
struct PadState {
  var x: Float = 0
  var y: Float = 0
  var cX: Float = 0
  var cY: Float = 0
  var buttons: UInt32 = 0

  init() {}

  init(_ pad: GCExtendedGamepad, swapAB: Bool) {
    x = pad.leftThumbstick.xAxis.value
    y = pad.leftThumbstick.yAxis.value
    cX = pad.rightThumbstick.xAxis.value
    cY = pad.rightThumbstick.yAxis.value
    let dpad = pad.dpad
    set(0, dpad.right.isPressed)
    set(1, dpad.left.isPressed)
    set(2, dpad.down.isPressed)
    set(3, dpad.up.isPressed)
    set(4, pad.buttonMenu.isPressed)
    set(5, pad.leftTrigger.isPressed || pad.rightTrigger.isPressed)
    set(swapAB ? 7 : 6, pad.buttonX.isPressed)
    set(swapAB ? 6 : 7, pad.buttonA.isPressed)
    set(8, pad.buttonB.isPressed)
    set(11, pad.buttonY.isPressed)
    set(12, pad.rightShoulder.isPressed)
    set(13, pad.leftShoulder.isPressed)
    set(15, pad.buttonOptions?.isPressed == true)
  }

  mutating func set(_ bit: Int, _ pressed: Bool) {
    if pressed { buttons |= 1 << bit }
  }

  func packed(deadzone: Double) -> UInt32 {
    var value = buttons
    if cX >= 0.5 { value |= 1 << 8 }
    if cX <= -0.5 { value |= 1 << 9 }
    if cY <= -0.5 { value |= 1 << 10 }
    if cY >= 0.5 { value |= 1 << 11 }
    let distance = (x * x + y * y).squareRoot()
    let cutoff = Float(min(max(deadzone, 0), 95) / 100)
    guard distance > cutoff else { return value }
    let radius = min(99, (distance - cutoff) * 85 / (1 - cutoff))
    func axis(_ a: Float) -> UInt32 {
      UInt32(UInt8(bitPattern: Int8(clamping: Int((a / distance * radius).rounded()))))
    }
    return value | (axis(x) << 16) | (axis(y) << 24)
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
  private var observers: [NSObjectProtocol] = []
  var reserveKeyboard = false { didSet { refresh() } }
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

  private func refresh() {
    let connected = GCController.controllers().filter { $0.extendedGamepad != nil }
    let next = assignedPorts(ports, available: connected, first: reserveKeyboard ? 1 : 0)
    for i in ports.indices where ports[i] !== next[i] {
      if ports[i] != nil { onDisconnect?(i) }
    }
    ports = next
  }
}
