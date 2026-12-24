import SwiftUI

extension Color {
  fileprivate init(rgb: Int) {
    self.init(
      red: Double(rgb >> 16) / 255, green: Double((rgb >> 8) & 255) / 255,
      blue: Double(rgb & 255) / 255)
  }
}

// Art uses a 320-point height. The sides can crop, but the slot and cartridge
// always scale together. The front of the slot hides the inserted edge.
struct LibraryBanner: View {
  let targeted: Bool
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    GeometryReader { proxy in
      let scale = max(1, proxy.size.height) / 320
      ZStack {
        backdrop
        console.offset(y: 95)
        CartelloCartridge()
          .offset(y: targeted ? 34 : -55)
          .frame(width: 340, height: 320)
          .mask(alignment: .top) { Rectangle().frame(height: 249) }
          .animation(reduceMotion ? nil : .smooth(duration: 0.28), value: targeted)
      }
      .frame(width: proxy.size.width / scale, height: 320)
      .scaleEffect(scale)
      .position(x: proxy.size.width / 2, y: proxy.size.height / 2)
    }
    .clipShape(.rect(cornerRadius: 24))
    .accessibilityHidden(true)
  }

  private var backdrop: some View {
    RadialGradient(
      colors: [0x00c7bf, 0x065b62, 0x062b3d, 0x061629].map(Color.init(rgb:)),
      center: UnitPoint(x: 0.5, y: 0.62), startRadius: 0, endRadius: 448
    )
    .overlay {
      // Echo the contours of the analog stick.
      ForEach(0..<11) { index in
        let size = CGFloat(300 + index * 62)
        RoundedRectangle(cornerRadius: size * 0.3, style: .circular)
          .stroke(.cyan.opacity(0.12), lineWidth: 1.25)
          .frame(width: size, height: size)
          .rotationEffect(.degrees(45))
      }
    }
  }

  private var console: some View {
    ZStack {
      RoundedRectangle(cornerRadius: 86, style: .circular)
        .fill(
          LinearGradient(
            colors: [0x3bb6b7, 0x065565, 0x073546, 0x051624].map(Color.init(rgb:)),
            startPoint: .top, endPoint: .bottom)
        )
        .overlay {
          RoundedRectangle(cornerRadius: 86, style: .circular).strokeBorder(
            .mint.opacity(0.52), lineWidth: 3)
        }
        .frame(width: 632, height: 204).offset(y: 61)
      ForEach([-1.0, 1.0], id: \.self) { side in
        VStack(spacing: 4) {
          ForEach(0..<6) { _ in
            Capsule().fill(.black.opacity(0.6)).frame(width: 32, height: 4)
              .shadow(color: .mint.opacity(0.32), radius: 0, y: 1.5)
          }
        }.offset(x: side * 266, y: 20)
        // Power slider and reset button, recessed in the shell.
        let shape = RoundedRectangle(cornerRadius: side < 0 ? 8 : 22, style: .circular)
        shape.fill(Color(rgb: 0x041722))
          .frame(width: 44, height: side < 0 ? 61 : 38)
          .overlay(alignment: .bottom) {
            shape.fill(
              LinearGradient(
                colors: [0x647985, 0x202f3e].map(Color.init(rgb:)),
                startPoint: .top, endPoint: .bottom)
            )
            .overlay { shape.stroke(.white.opacity(0.32), lineWidth: 1.5) }
            .frame(width: 36, height: 28)
            .padding(.bottom, 6)
          }
          .shadow(color: .mint.opacity(0.5), radius: 1, y: 2)
          .offset(x: side * 211, y: 17)
      }
      Ellipse()
        .fill(
          LinearGradient(
            colors: [0x65e6df, 0x117583, 0x063849, 0x051625].map(Color.init(rgb:)),
            startPoint: .top, endPoint: .bottom)
        )
        .overlay { Ellipse().stroke(.white.opacity(0.22), lineWidth: 2) }
        .frame(width: 358, height: 94).offset(y: -6)
        .shadow(color: .black.opacity(0.5), radius: 4, y: 5)
      Capsule().fill(Color(rgb: 0x030b14))
        .frame(width: 264, height: 24)
        .overlay { Capsule().strokeBorder(.black.opacity(0.5), lineWidth: 4) }
        .shadow(color: .white.opacity(0.48), radius: 1, y: 2)
        .shadow(color: .cyan.opacity(targeted ? 0.9 : 0.28), radius: 12)
        .offset(y: -18)
      Circle().fill(Color(rgb: 0xffe991)).frame(width: 10)
        .overlay { Circle().stroke(.orange, lineWidth: 2) }
        .shadow(color: .orange, radius: 5)
        .shadow(color: .orange, radius: 12)
        .offset(y: 17)
    }
  }
}

private struct Shell: Shape {
  func path(in rect: CGRect) -> Path {
    let w = rect.width
    let h = rect.height
    var p = Path()
    p.move(to: CGPoint(x: 0, y: h * 0.23))
    p.addQuadCurve(to: CGPoint(x: w * 0.07, y: h * 0.13), control: CGPoint(x: 0, y: h * 0.15))
    p.addQuadCurve(
      to: CGPoint(x: w * 0.93, y: h * 0.13), control: CGPoint(x: w * 0.5, y: -h * 0.075))
    p.addQuadCurve(to: CGPoint(x: w, y: h * 0.23), control: CGPoint(x: w, y: h * 0.15))
    for (x, y) in [(1.0, 0.87), (0.92, 0.87), (0.92, 1), (0.08, 1), (0.08, 0.87), (0, 0.87)] {
      p.addLine(to: CGPoint(x: w * x, y: h * y))
    }
    p.closeSubpath()
    return p
  }
}

private struct CartelloCartridge: View {
  static let size = CGSize(width: 238, height: 154)

  var body: some View {
    ZStack {
      Shell().fill(Color(rgb: 0x526478)).offset(y: 5)
      Shell().fill(
        LinearGradient(
          colors: [0xfaffff, 0xcad6e3, 0x99adc2, 0x798da6].map(Color.init(rgb:)),
          startPoint: .topLeading, endPoint: .bottomTrailing)
      )
      .overlay { Shell().stroke(.white.opacity(0.55), lineWidth: 1.6) }
      ForEach([-1.0, 1.0], id: \.self) { side in
        VStack(spacing: 6) {
          ForEach(0..<6) { _ in
            Capsule().fill(.black.opacity(0.32)).frame(width: 24, height: 4)
              .shadow(color: .white.opacity(0.78), radius: 0, y: 1.5)
          }
        }.offset(x: side * 101)
      }
      ZStack {
        LinearGradient(
          colors: [0x0b5263, 0x062337, 0x051528].map(Color.init(rgb:)),
          startPoint: .topLeading, endPoint: .bottomTrailing)
        HStack(spacing: 3) {
          ForEach([0x0e999f, 0x60e8d5, 0xffbf61], id: \.self) { rgb in
            Rectangle().fill(Color(rgb: rgb)).frame(width: 6)
          }
        }.rotationEffect(.degrees(32)).offset(x: 57, y: 49)
        Text("Cartello").font(.system(size: 28, weight: .heavy, design: .rounded))
          .tracking(-0.9).foregroundStyle(.white)
      }
      .frame(width: 158, height: 97)
      .clipShape(.rect(cornerRadius: 9))
      .overlay {
        RoundedRectangle(cornerRadius: 9).strokeBorder(.black.opacity(0.45), lineWidth: 3)
      }
      .shadow(color: .white.opacity(0.72), radius: 0, y: 2)
      Image(systemName: "arrowtriangle.down.fill").font(.system(size: 11))
        .foregroundStyle(.black.opacity(0.38))
        .shadow(color: .white.opacity(0.7), radius: 0, y: 1.5).offset(y: 62)
    }
    .frame(width: Self.size.width, height: Self.size.height)
    .shadow(color: .black.opacity(0.34), radius: 12, y: 10)
  }
}

/// The same physical cartridge as the welcome banner, without the console or backdrop.
struct CartridgePlaceholder: View {
  var body: some View {
    GeometryReader { proxy in
      let size = CartelloCartridge.size
      let scale = min(proxy.size.width / size.width, proxy.size.height / size.height) * 0.88
      CartelloCartridge()
        .scaleEffect(scale)
        .position(x: proxy.size.width / 2, y: proxy.size.height / 2 - 3 * scale)
    }
    .accessibilityHidden(true)
  }
}
