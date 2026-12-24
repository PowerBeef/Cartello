extension PadInput {
  func shoulderLabel(_ source: PadSource) -> String? {
    let isLeft = self == .leftShoulder || self == .leftTrigger
    let side = isLeft ? "L" : "R"
    let trigger = self == .leftTrigger || self == .rightTrigger
    guard trigger || self == .leftShoulder || self == .rightShoulder else { return nil }
    if source.family == .n64 { return trigger ? (isLeft ? "Z" : "ZR") : side }
    if let native = source.buttons[self]?.name, !native.isEmpty, native.count <= 4 { return native }
    if source.family == .playStation { return side + (trigger ? "2" : "1") }
    if source.xboxMode { return side + (trigger ? "T" : "B") }
    if source.family == .nintendo || (source.family == .eightBitDo && !source.xboxMode) {
      return (trigger ? "Z" : "") + side
    }
    return nil
  }

  func glyph(_ source: PadSource?) -> String? {
    guard let source, source.available.contains(self) else { return nil }
    if let symbol = source.buttons[self]?.symbol, !symbol.isEmpty { return symbol }
    if let shoulder = shoulderLabel(source) {
      if shoulder.count == 1 { return shoulder.lowercased() + ".circle" }
      let shape = self == .leftTrigger || self == .rightTrigger ? "roundedtop" : "roundedbottom"
      return shoulder.lowercased() + ".button." + shape + ".horizontal"
    }
    if source.family == .n64 {
      switch self {
      case .south: return "a.circle"
      case .west: return "b.circle"
      default: break
      }
    }
    let faces: [PadInput] = [.south, .east, .west, .north]
    if let i = faces.firstIndex(of: self) {
      if source.family == .playStation {
        return ["xmark", "circle", "square", "triangle"][i] + ".circle"
      }
      if source.family == .generic { return nil }
      return source.letter(self) + ".circle"
    }
    if source.family == .nintendo || (source.family == .eightBitDo && !source.xboxMode) {
      if self == .menu { return "plus.circle" }
      if self == .options { return "minus.circle" }
    }
    switch self {
    case .menu: return "line.3.horizontal.circle"
    case .options: return "ellipsis.circle"
    case .leftShoulder: return "l.circle"
    case .rightShoulder: return "r.circle"
    case .leftTrigger: return "lt.button.roundedtop.horizontal"
    case .rightTrigger: return "rt.button.roundedtop.horizontal"
    case .leftClick: return "l.joystick.press.down"
    case .rightClick: return "r.joystick.press.down"
    case .dUp, .stickUp: return "arrow.up.circle"
    case .dDown, .stickDown: return "arrow.down.circle"
    case .dLeft, .stickLeft: return "arrow.left.circle"
    case .dRight, .stickRight: return "arrow.right.circle"
    default: return nil
    }
  }
}
