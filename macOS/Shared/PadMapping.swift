import GameController

// Raw values are the controller bits in src/ui/input_profile.rs. Bit 15
// selects the player's shortcuts and must never become an N64 button.
enum PadAction: Int, CaseIterable, Identifiable {
  case dRight, dLeft, dDown, dUp, start, z, b, a, cRight, cLeft, cDown, cUp, r, l
  case shortcuts = 15

  var id: Int { rawValue }
  var mask: UInt32 { 1 << rawValue }
}

// Face positions follow Apple's extended gamepad layout across controller
// families. Stick directions always refer to the stick opposite the N64 stick.
enum PadInput: String, Codable, CaseIterable {
  case south, west, east, north, menu, options
  case leftShoulder, rightShoulder, leftTrigger, rightTrigger, leftClick, rightClick
  case dUp, dDown, dLeft, dRight
  case stickUp, stickDown, stickLeft, stickRight

  func button(on pad: GCExtendedGamepad) -> GCControllerButtonInput? {
    switch self {
    case .south: pad.buttonA
    case .west: pad.buttonX
    case .east: pad.buttonB
    case .north: pad.buttonY
    case .menu: pad.buttonMenu
    case .options: pad.buttonOptions
    case .leftShoulder: pad.leftShoulder
    case .rightShoulder: pad.rightShoulder
    case .leftTrigger: pad.leftTrigger
    case .rightTrigger: pad.rightTrigger
    case .leftClick: pad.leftThumbstickButton
    case .rightClick: pad.rightThumbstickButton
    case .dUp: pad.dpad.up
    case .dDown: pad.dpad.down
    case .dLeft: pad.dpad.left
    case .dRight: pad.dpad.right
    case .stickUp, .stickDown, .stickLeft, .stickRight: nil
    }
  }
}

struct PadLayout: Codable, Equatable {
  // Store by wire bit, independently of the order shown in the editor.
  private var bindings: [Int: [PadInput]] = [
    PadAction.a.id: [.south], PadAction.b.id: [.west], PadAction.start.id: [.menu],
    PadAction.z.id: [.leftTrigger, .rightTrigger],
    PadAction.l.id: [.leftShoulder], PadAction.r.id: [.rightShoulder],
    PadAction.cUp.id: [.stickUp, .north], PadAction.cDown.id: [.stickDown],
    PadAction.cLeft.id: [.stickLeft], PadAction.cRight.id: [.stickRight, .east],
    PadAction.dUp.id: [.dUp], PadAction.dDown.id: [.dDown],
    PadAction.dLeft.id: [.dLeft], PadAction.dRight.id: [.dRight],
    PadAction.shortcuts.id: [.options],
  ]
  var rumbleEnabled: Bool?
  var dpadAsStick: Bool?
  var rightStick = false
  var invertX = false
  var invertY = false
  var deadzone = 10.0
  var sensitivity = 100.0
  var threshold = 50.0

  subscript(_ action: PadAction) -> [PadInput] { bindings[action.id] ?? [] }

  func owner(of input: PadInput) -> PadAction? {
    PadAction.allCases.first { self[$0].contains(input) }
  }

  // An input has one owner. Trading occupied slots keeps both actions usable.
  func assigning(_ slots: [PadInput?], to action: PadAction) -> Self {
    let inputs = slots.compactMap { $0 }
    guard slots.count <= 2, Set(inputs).count == inputs.count else { return self }
    var result = self
    let pair = self[action]
    for (slot, input) in slots.enumerated() {
      guard let input, let other = owner(of: input), other != action else { continue }
      let previous = slot < pair.count ? pair[slot] : nil
      result.bindings[other.id] = result[other].compactMap { old in
        guard old == input else { return old }
        guard let previous, !inputs.contains(previous) else { return nil }
        return previous
      }
    }
    result.bindings[action.id] = inputs
    return result
  }

  mutating func swapAB() {
    let a = self[.a]
    bindings[PadAction.a.id] = self[.b]
    bindings[PadAction.b.id] = a
  }

  // Keep each physical control assigned once. On lettered pads, match the
  // printed A/B labels (including Nintendo's reversed physical positions).
  static func automatic(for source: PadSource) -> Self {
    var layout = PadLayout()
    let available = source.available
    var used = Set<PadInput>()
    func set(_ action: PadAction, _ candidates: [PadInput], limit: Int = 1) {
      let selected = candidates.filter { available.contains($0) && !used.contains($0) }.prefix(
        limit)
      layout.bindings[action.id] = Array(selected)
      used.formUnion(selected)
    }
    let lettered = [.nintendo, .xbox, .eightBitDo].contains(source.family)
    let faces: [PadInput] = [.south, .east, .west, .north]
    func labeled(_ letter: String) -> [PadInput] {
      guard lettered else { return [] }
      return faces.filter { source.letter($0) == letter }
    }
    set(.a, labeled("a") + [.south])
    set(.b, labeled("b") + (lettered ? [.east, .west, .south] : [.west, .east]))
    set(.start, [.menu, .options, .rightClick])
    if source.family == .n64 {
      set(.z, [.leftTrigger])
      set(.shortcuts, [.rightTrigger, .options])
    } else {
      set(.z, [.leftTrigger, .rightTrigger], limit: 2)
      if layout[.z].isEmpty { set(.z, [.leftShoulder, .rightShoulder]) }
      set(.shortcuts, [.options, .leftClick, .rightClick])
    }
    set(.l, [.leftShoulder])
    set(.r, [.rightShoulder])
    set(.cUp, [.stickUp, .north], limit: 2)
    set(.cDown, [.stickDown])
    set(.cLeft, [.stickLeft, .west], limit: 2)
    set(.cRight, [.stickRight, .east, .south], limit: 2)
    for (action, key) in zip([PadAction.dUp, .dDown, .dLeft, .dRight], PadInput.directions) {
      set(action, [key])
    }
    return layout
  }
}

// Resolve input objects on attachment. No name matching or preference lookup
// runs per poll. The player and the live preview read exactly the same values.
struct PadMapper {
  let layout: PadLayout
  private let buttons: [(() -> Bool, UInt32)]
  private let stick: PadAxes?

  init(_ layout: PadLayout, source: PadSource) {
    self.layout = layout
    stick = source.primary(layout)
    buttons = PadAction.allCases.flatMap { action in
      layout[action].compactMap { input in
        source.press(input, layout: layout).map { ($0, action.mask) }
      }
    }
  }

  func read() -> UInt32 {
    var state = PadState()
    for (pressed, mask) in buttons where pressed() { state.buttons |= mask }
    if let (x, y) = stick?.read() {
      state.x = x * (layout.invertX ? -1 : 1)
      state.y = y * (layout.invertY ? -1 : 1)
    }
    return state.packed(deadzone: layout.deadzone, sensitivity: layout.sensitivity)
  }
}

// Ignore held inputs when opening the editor or changing controller.
struct PadRecorder {
  private var previous: Set<PadInput>?

  mutating func sample(_ down: Set<PadInput>) -> PadInput? {
    defer { previous = down }
    guard let previous else { return nil }
    let new = down.subtracting(previous)
    return new.count == 1 ? new.first : nil
  }
}
