import SwiftUI

// Hit targets and the stick cap use the viewBox of Controller.svg. The rear
// trigger sits behind the center grip, so show its label only when active.
struct ControllerPreview: View {
  let value: UInt32
  @Binding var highlight: PadAction?
  let edit: (PadAction) -> Void
  let sticks: () -> Void

  private static let centers: [PadAction: CGPoint] = [
    .l: .init(x: 201, y: 125), .r: .init(x: 759, y: 125), .z: .init(x: 480, y: 710),
    .dLeft: .init(x: 145, y: 313), .dRight: .init(x: 251, y: 313),
    .dUp: .init(x: 198, y: 260), .dDown: .init(x: 198, y: 366),
    .start: .init(x: 480, y: 338), .b: .init(x: 657, y: 331), .a: .init(x: 723, y: 397),
    .cLeft: .init(x: 736, y: 277), .cRight: .init(x: 844, y: 277),
    .cUp: .init(x: 790, y: 224), .cDown: .init(x: 790, y: 331),
  ]

  private static let drawing = Bundle.main.url(forResource: "Controller", withExtension: "svg")
    .flatMap { NSImage(contentsOf: $0) }

  @ViewBuilder private var art: some View {
    if let drawing = Self.drawing {
      Image(nsImage: drawing).resizable().accessibilityHidden(true)
    }
  }

  var body: some View {
    GeometryReader { geo in
      let scale = geo.size.width / 960
      ZStack {
        art.shadow(color: .black.opacity(0.19), radius: 8, y: 7)
        if value >> 16 != 0 {
          // Slide just the cap. Cover its neutral position inside the gate.
          let x = CGFloat(Int8(truncatingIfNeeded: value >> 16))
          let y = CGFloat(Int8(truncatingIfNeeded: value >> 24))
          Circle().fill(Color(white: 0.15)).frame(width: 92 * scale)
            .position(x: 480 * scale, y: 520 * scale)
          art.mask {
            Circle().frame(width: 92 * scale).position(x: 480 * scale, y: 520 * scale)
          }
          .shadow(color: .black.opacity(0.5), radius: 1.5, y: 1.5)
          .offset(x: x * 0.49 * scale, y: -y * 0.49 * scale)
        }
        ForEach(PadAction.allCases) { action in
          if let point = Self.centers[action] {
            target(action, scale: scale)
              .position(x: point.x * scale, y: point.y * scale)
          }
        }
        Button(action: sticks) {
          Color.clear.frame(width: 192 * scale, height: 192 * scale).contentShape(.circle)
        }
        .buttonStyle(.plain).help("Adjust sticks").accessibilityLabel("Adjust sticks")
        .position(x: 480 * scale, y: 520 * scale)
      }
    }
    .aspectRatio(960 / 956, contentMode: .fit)
  }

  private func target(_ action: PadAction, scale: CGFloat) -> some View {
    let down = value & action.mask != 0
    let focused = down || highlight == action
    let shoulder = action == .l || action == .r
    let diameter: CGFloat = action.direction == nil ? 88 : 68
    let width = (shoulder ? 180 : diameter) * scale
    let height = (shoulder ? 44 : diameter) * scale
    return Button {
      edit(action)
    } label: {
      ZStack {
        if focused {
          Capsule(style: .circular).fill(down ? Color.accentColor.opacity(0.45) : .clear)
            .overlay { Capsule(style: .circular).stroke(.white, lineWidth: 2) }
            .shadow(color: .accentColor, radius: 4)
            .rotationEffect(.degrees(shoulder ? (action == .r ? 9 : -9) : 0))
          if shoulder || action == .z {
            Text(String(action.title.prefix(1))).font(.headline)
              .foregroundStyle(.white).shadow(color: .black, radius: 2)
          }
        }
      }
      .frame(width: width, height: height)
      .frame(minWidth: 18, minHeight: 18).contentShape(.capsule)
    }
    .buttonStyle(.plain)
    .onHover { over in
      if over { highlight = action } else if highlight == action { highlight = nil }
    }
    .help(action == .z ? "Map Z Trigger (back)" : "Map \(action.title)")
    .accessibilityLabel("Map \(action.title)")
    .accessibilityValue(down ? "Pressed" : "Released")
  }
}
