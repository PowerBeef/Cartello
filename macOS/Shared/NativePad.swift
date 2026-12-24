import GameController

// Match stable element aliases first. Localized text is only a fallback for
// hardware-specific elements (notably Nintendo's C cluster and rear trigger).
private func token(_ name: String) -> String {
  name.lowercased().filter { $0.isLetter || $0.isNumber }
}

enum PadFamily: String {
  case n64 = "Nintendo 64"
  case playStation = "PlayStation"
  case xbox = "Xbox"
  case nintendo = "Nintendo"
  case eightBitDo = "8BitDo"
  case generic = "Gamepad"

  static func detect(category: String, name: String) -> Self {
    let model = token(name)
    let description = token(category) + model
    if description.contains("8bitdo") { return .eightBitDo }
    if description.contains("nintendo64") || description.contains("n64controller")
      || description.contains("switchn64")
      || model == "n64"
    {
      return .n64
    }
    if ["dualshock", "dualsense", "playstation"].contains(where: description.contains) {
      return .playStation
    }
    if description.contains("xbox") { return .xbox }
    if ["nintendo", "switch", "joycon", "snes"].contains(where: description.contains)
      || model == "procontroller"
    {
      return .nintendo
    }
    return .generic
  }
}

struct PadButton {
  var aliases: Set<String> = []
  var name: String?
  var symbol: String?
  let pressed: () -> Bool
}

struct PadAxes {
  var aliases: Set<String> = []
  var name: String?
  var analog = true
  var pressed: ((PadInput) -> Bool)?
  let read: () -> (Float, Float)

  func isPressed(_ key: PadInput) -> Bool {
    pressed?(key) ?? (key.direction(read()) >= 0.5)
  }
}

struct PadHardware {
  var category: String
  var name: String
  var buttons: [PadButton]
  var directions: [PadAxes]

  init(category: String, name: String, buttons: [PadButton], directions: [PadAxes]) {
    self.category = category
    self.name = name
    self.buttons = buttons
    self.directions = directions
  }

  init(_ controller: GCController, input: GCControllerLiveInput) {
    self.init(
      category: controller.productCategory,
      name: controller.vendorName ?? controller.productCategory,
      buttons: input.buttons.map { button in
        PadButton(
          aliases: button.aliases, name: button.localizedName, symbol: button.sfSymbolsName,
          pressed: { button.pressedInput.isPressed })
      },
      directions: input.dpads.map { pad in
        PadAxes(
          aliases: pad.aliases, name: pad.localizedName, analog: pad.xAxis.isAnalog,
          pressed: { key in
            switch key {
            case .stickUp, .dUp: pad.up.isPressed
            case .stickDown, .dDown: pad.down.isPressed
            case .stickLeft, .dLeft: pad.left.isPressed
            case .stickRight, .dRight: pad.right.isPressed
            default: false
            }
          }, read: { (pad.xAxis.value, pad.yAxis.value) })
      })
  }
}

// Keep the live input objects alive while the controller is connected. Resolve
// names, shapes and available controls once, outside the player's polling loop.
struct PadSource {
  let name: String
  let category: String
  let family: PadFamily
  var buttons: [PadInput: PadButton] = [:]
  var left: PadAxes?
  var right: PadAxes?
  var cross: PadAxes?
  var xboxMode: Bool { family == .xbox || token(category).contains("xbox") }
  var dualStick: Bool { left != nil && right != nil }
  var digitalOnly: Bool { left == nil && cross != nil }

  // Prefer the symbol printed on the controller. Depending on the connection
  // mode, the bottom button of the same pad may be reported as A or B.
  func letter(_ key: PadInput) -> String {
    let button = buttons[key]
    let words = button?.name?.lowercased().split(separator: " ") ?? []
    for letter in ["a", "b", "x", "y"] {
      if button?.symbol?.lowercased().hasPrefix(letter + ".") == true
        || words.contains(Substring(letter))
      {
        return letter
      }
    }
    let reversed = family == .nintendo || token(category).contains("switch")
    switch key {
    case .south: return reversed ? "b" : "a"
    case .east: return reversed ? "a" : "b"
    case .west: return reversed ? "y" : "x"
    default: return reversed ? "x" : "y"
    }
  }

  var available: Set<PadInput> {
    var result = Set(buttons.keys)
    if dualStick { result.formUnion(PadInput.stickDirections) }
    if cross != nil { result.formUnion(PadInput.directions) }
    return result
  }

  // The public framework doesn't give a persistent serial number. Include
  // the reported input set so a different controller mode gets its own setup.
  var model: String {
    let keys = available
    let controls = PadInput.allCases.map { keys.contains($0) ? "1" : "0" }.joined()
    return [family.rawValue, token(category), token(name), controls, digitalOnly ? "d" : "a"]
      .joined(separator: "/")
  }

  init?(_ controller: GCController) {
    let input = controller.input
    // Some devices publish only the mapped profile. Apple's synthetic pads
    // publish neither live profile, but still supply an extended gamepad.
    let raw = input.unmapped.flatMap { PadSource(PadHardware(controller, input: $0)) }
    if let live = raw ?? PadSource(PadHardware(controller, input: input)),
      live.dualStick || live.family == .n64 || controller.extendedGamepad == nil
    {
      self = live
    } else if let pad = controller.extendedGamepad {
      self.init(
        extended: pad, category: controller.productCategory,
        name: controller.vendorName ?? controller.productCategory)
    } else {
      return nil
    }
  }

  // Apple snapshots and some legacy controllers only populate extendedGamepad.
  init(extended pad: GCExtendedGamepad, category: String = "MFi", name: String = "Gamepad") {
    self.name = name
    self.category = category
    family = .detect(category: category, name: name)
    for input in PadInput.allCases {
      if let button = input.button(on: pad) {
        buttons[input] = PadButton(
          name: button.localizedName, symbol: button.sfSymbolsName,
          pressed: { button.isPressed })
      }
    }
    func axes(_ pad: GCControllerDirectionPad) -> PadAxes {
      PadAxes(read: { (pad.xAxis.value, pad.yAxis.value) })
    }
    left = axes(pad.leftThumbstick)
    right = axes(pad.rightThumbstick)
    cross = axes(pad.dpad)
  }

  init?(_ hardware: PadHardware) {
    name = hardware.name
    category = hardware.category
    guard !token(category).contains("remote") else { return nil }
    var axes = hardware.directions
    func takePad(_ names: [String]) -> PadAxes? {
      let index =
        axes.firstIndex { $0.aliases.map(token).contains(where: names.contains) }
        ?? axes.firstIndex { names.contains(token($0.name ?? "")) }
      return index.map { axes.remove(at: $0) }
    }
    left = takePad([
      "leftthumbstick", "thumbstick", "controlstick", "leftstick", "analogstick", "stick",
    ])
    right = takePad(["rightthumbstick", "rightstick"])
    let cluster = takePad(["cbuttons", "cbutton", "cpad", "cdirectionpad", "cdirectionalpad"])
    cross = takePad(["directionpad", "directionalpad", "dpad", "controlpad"])
    if left == nil, let i = axes.firstIndex(where: \.analog) { left = axes.remove(at: i) }
    if left == nil, let single = right {
      left = single
      right = nil
    }
    if cross == nil, let i = axes.firstIndex(where: { !$0.analog }) { cross = axes.remove(at: i) }
    let detected = PadFamily.detect(category: category, name: name)
    family = cluster != nil && left != nil && cross != nil ? .n64 : detected

    var keys = hardware.buttons
    func bind(_ key: PadInput, _ names: [String]) {
      for id in names {
        if let i = keys.firstIndex(where: { $0.aliases.map(token).contains(id) })
          ?? keys.firstIndex(where: { token($0.name ?? "") == id })
        {
          buttons[key] = keys.remove(at: i)
          return
        }
      }
    }
    bind(.south, ["buttona", "abutton", "a", "buttoncross", "cross"])
    bind(
      .menu,
      ["buttonmenu", "menubutton", "menu", "startbutton", "buttonstart", "start", "plusbutton"])
    bind(
      .options,
      [
        "buttonoptions", "optionsbutton", "options", "minusbutton", "selectbutton", "select",
        "viewbutton", "buttonview", "backbutton", "buttonminus", "buttonselect", "buttonshare",
        "buttoncreate",
      ])
    bind(.leftShoulder, ["leftshoulder", "leftbumper", "lbutton", "buttonl", "l", "l1"])
    bind(.rightShoulder, ["rightshoulder", "rightbumper", "rbutton", "buttonr", "r", "r1"])
    if family == .n64 {
      bind(.west, ["buttonb", "bbutton", "b", "buttonx"])
      bind(.leftTrigger, ["zbutton", "buttonz", "z", "trigger", "lefttrigger", "zlbutton"])
      bind(.rightTrigger, ["zrbutton", "buttonzr", "zr", "righttrigger"])
      // The N64 controller has two direction pads and one analog stick.
      // Its four yellow buttons also appear individually on some profiles.
      let cPad = cluster ?? axes.first ?? right
      right = nil
      if let cPad {
        for key in PadInput.stickDirections {
          buttons[key] = PadButton(pressed: { cPad.isPressed(key) })
        }
      } else {
        for (key, direction) in zip(PadInput.stickDirections, ["up", "down", "left", "right"]) {
          bind(key, ["c" + direction, "cbutton" + direction, "buttonc" + direction])
        }
      }
    } else {
      bind(.west, ["buttonx", "xbutton", "x", "square"])
      bind(.east, ["buttonb", "bbutton", "b", "circle"])
      bind(.north, ["buttony", "ybutton", "y", "triangle"])
      bind(.leftTrigger, ["lefttrigger", "zlbutton", "l2", "trigger"])
      bind(.rightTrigger, ["righttrigger", "zrbutton", "r2"])
      bind(.leftClick, ["leftthumbstickbutton", "thumbstickbutton", "l3"])
      bind(.rightClick, ["rightthumbstickbutton", "r3"])
    }
    guard left != nil || cross != nil, buttons[.south] != nil,
      buttons[.west] != nil || buttons[.east] != nil
    else { return nil }
  }

  func primary(_ layout: PadLayout) -> PadAxes? {
    if digitalOnly { return layout.dpadAsStick == false ? nil : cross }
    return dualStick && layout.rightStick ? right : left
  }

  func press(_ input: PadInput, layout: PadLayout) -> (() -> Bool)? {
    if let button = buttons[input] { return button.pressed }
    if PadInput.directions.contains(input) {
      if digitalOnly && layout.dpadAsStick != false { return nil }
      if let cross { return { cross.isPressed(input) } }
    }
    guard dualStick, PadInput.stickDirections.contains(input),
      let stick = layout.rightStick ? left : right
    else { return nil }
    let cutoff = Float(min(95, max(10, layout.threshold)) / 100)
    return { input.direction(stick.read()) >= cutoff }
  }
}

extension PadInput {
  static let directions: [Self] = [.dUp, .dDown, .dLeft, .dRight]
  static let stickDirections: [Self] = [.stickUp, .stickDown, .stickLeft, .stickRight]

  fileprivate func direction(_ axes: (Float, Float)) -> Float {
    switch self {
    case .dRight, .stickRight: axes.0
    case .dLeft, .stickLeft: -axes.0
    case .dUp, .stickUp: axes.1
    case .dDown, .stickDown: -axes.1
    default: 0
    }
  }
}
