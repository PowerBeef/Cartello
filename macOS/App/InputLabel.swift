import SwiftUI

extension PadInput {
  func name(_ pad: PadSource?, layout: PadLayout) -> String {
    if let pad, let shoulder = shoulderLabel(pad) { return shoulder }
    if let pad, pad.family == .n64 {
      switch self {
      case .south: return "A"
      case .west: return "B"
      case .menu: return "Start"
      case .stickUp: return "C Up"
      case .stickLeft: return "C Left"
      case .stickDown: return "C Down"
      case .stickRight: return "C Right"
      default: break
      }
    }
    if let name = pad?.buttons[self]?.name, !name.isEmpty { return name }
    if let pad, pad.family == .nintendo || (pad.family == .eightBitDo && !pad.xboxMode) {
      if self == .menu { return "Plus" }
      if self == .options { return "Minus" }
    }
    if pad?.xboxMode == true && self == .options { return "View" }
    if pad?.family == .playStation {
      if self == .menu { return "Options" }
      if self == .options { return "Create" }
    }
    if let pad, pad.family != .generic,
      let i = [Self.south, .east, .west, .north].firstIndex(of: self)
    {
      if pad.family == .playStation { return ["Cross", "Circle", "Square", "Triangle"][i] }
      return pad.letter(self).uppercased()
    }
    let stick = layout.rightStick ? "Left Stick" : "Right Stick"
    switch self {
    case .south: return "Bottom Face"
    case .west: return "Left Face"
    case .east: return "Right Face"
    case .north: return "Top Face"
    case .menu: return "Menu"
    case .options: return "Options"
    case .leftShoulder: return "Left Shoulder"
    case .rightShoulder: return "Right Shoulder"
    case .leftTrigger: return "Left Trigger"
    case .rightTrigger: return "Right Trigger"
    case .leftClick: return "Left Stick Click"
    case .rightClick: return "Right Stick Click"
    case .dUp: return "D-Pad Up"
    case .dDown: return "D-Pad Down"
    case .dLeft: return "D-Pad Left"
    case .dRight: return "D-Pad Right"
    case .stickUp: return "\(stick) Up"
    case .stickDown: return "\(stick) Down"
    case .stickLeft: return "\(stick) Left"
    case .stickRight: return "\(stick) Right"
    }
  }
}

struct InputLabel: View {
  let input: PadInput
  let pad: PadSource?
  let layout: PadLayout

  var body: some View {
    let text = input.name(pad, layout: layout)
    if let pad, pad.press(input, layout: layout) == nil {
      Label(text, systemImage: "exclamationmark.triangle")
        .help("Unavailable on this layout. Choose another input.")
    } else if let symbol = input.glyph(pad),
      let image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
    {
      Label {
        Text(text)
      } icon: {
        Image(nsImage: image).imageScale(.large)
      }
    } else {
      Text(text)
    }
  }
}
