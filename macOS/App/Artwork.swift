import SwiftUI

// Original vector art, including the game tiles. No cover service or network
// permission is needed. Drawing coordinates use a 900 × 320 landscape.
extension Color {
  fileprivate init(rgb: Int) {
    self.init(
      red: Double(rgb >> 16) / 255, green: Double((rgb >> 8) & 255) / 255,
      blue: Double(rgb & 255) / 255)
  }
}

struct Landscape: View {
  var body: some View {
    Canvas { context, size in
      context.scaleBy(x: size.width / 900, y: size.height / 320)
      func paint(_ path: Path, _ colors: [Int], from: CGFloat, to: CGFloat) {
        context.fill(
          path,
          with: .linearGradient(
            Gradient(colors: colors.map(Color.init(rgb:))),
            startPoint: CGPoint(x: 450, y: from), endPoint: CGPoint(x: 450, y: to)))
      }
      func polygon(_ points: [(CGFloat, CGFloat)], _ color: Int) {
        var shape = Path()
        shape.addLines(points.map { CGPoint(x: $0.0, y: $0.1) })
        shape.closeSubpath()
        context.fill(shape, with: .color(Color(rgb: color)))
      }
      paint(
        Path(CGRect(x: 0, y: 0, width: 900, height: 320)),
        [0x101737, 0x343c83, 0xab629c, 0xff9a78, 0xffcf8c], from: 0, to: 220)
      for i in 0..<126 {
        let x = CGFloat((i * 3571 + 53) % 919)
        let y = CGFloat((i * i * 17 + 37) % 149)
        let d: CGFloat = i % 7 == 0 ? 2 : 1
        context.fill(
          Path(ellipseIn: CGRect(x: x, y: y, width: d, height: d)),
          with: .color(.white.opacity(i.isMultiple(of: 2) ? 0.6 : 0.3)))
      }
      for (x, y) in [(152.0, 81.0), (685, 62), (766, 102), (283, 49)] {
        polygon(
          [
            (x - 5, y), (x - 1, y - 1), (x, y - 7), (x + 1, y - 1), (x + 5, y), (x + 1, y + 1),
            (x, y + 7), (x - 1, y + 1),
          ], 0xffe9d1)
      }
      paint(
        Path(ellipseIn: CGRect(x: 550, y: 106, width: 117, height: 117)),
        [0xfff6bf, 0xffb26d], from: 112, to: 198)
      polygon(
        [
          (0, 131), (73, 112), (175, 166), (233, 152), (359, 211), (493, 167), (579, 202),
          (731, 128), (811, 153), (900, 102), (900, 232), (0, 232),
        ], 0x785693)
      polygon(
        [
          (0, 158), (138, 112), (241, 190), (260, 182), (389, 221), (557, 208), (674, 165),
          (713, 177), (820, 97), (900, 144), (900, 232), (0, 232),
        ], 0x4a4687)
      polygon([(138, 112), (241, 190), (197, 176), (179, 158), (177, 167)], 0xb36da0)
      polygon([(820, 97), (801, 137), (791, 133), (751, 172), (767, 152), (713, 177)], 0xb36da0)
      polygon(
        [
          (0, 110), (56, 133), (171, 202), (211, 194), (363, 225), (628, 222), (760, 174),
          (773, 178), (857, 123), (900, 116), (900, 240), (0, 240),
        ], 0x2d336a)
      paint(
        Path(CGRect(x: 0, y: 223, width: 900, height: 97)),
        [0xf58d89, 0x925799, 0x423d85, 0x202655], from: 223, to: 320)
      for i in 0..<50 {
        let x = CGFloat((i * 131) % 900)
        let y = CGFloat(224 + (i * i * 3) % 89)
        context.fill(
          Path(CGRect(x: x, y: y, width: CGFloat(i % 10) * 7 + 15, height: 1)),
          with: .color(.white.opacity(0.16)))
      }
      for i in 0..<17 {
        let y = CGFloat(i * 4 + 224)
        let x = CGFloat(578 + (i * 19) % 33)
        context.fill(
          Path(CGRect(x: x, y: y, width: CGFloat(60 - i * 3), height: 2)),
          with: .color(.orange.opacity(0.55)))
      }
      for side in 0...1 {
        let edge: CGFloat = side == 0 ? 0 : 900
        let dir: CGFloat = side == 0 ? 1 : -1
        for layer in 0...1 {
          let ink = layer == 0 ? 0x1b2352 : 0x101735
          let base: CGFloat = layer == 0 ? 194 : 238
          let span: CGFloat = layer == 0 ? 300 : 350
          for i in 0..<54 {
            let offset = CGFloat(i) / 54
            let x = edge + dir * span * offset
            let y = base + (layer == 0 ? 60 : 83) * offset
            let h = CGFloat(30 + ((i + side) * 47) % 83) * (1 - offset)
            for j in 0..<3 {
              let tip = y - h + CGFloat(j) * h * 0.22
              let w = h * (0.12 + CGFloat(j) * 0.04)
              polygon([(x, tip), (x - w, tip + h * 0.6), (x + w, tip + h * 0.6)], ink)
            }
          }
          polygon(
            [(edge, base - 5), (edge + dir * span, base + (layer == 0 ? 57 : 81)), (edge, 320)], ink
          )
          polygon(
            [
              (edge, base), (edge + dir * span, base + (layer == 0 ? 57 : 81)),
              (edge + dir * span * 0.65, 320), (edge, 320),
            ], ink)
        }
      }
    }
    .accessibilityHidden(true)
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

struct Cartridge: View {
  var hue = 0.56
  var body: some View {
    GeometryReader { geo in
      let w = geo.size.width
      let h = geo.size.height
      let tint = Color(hue: hue, saturation: 0.8, brightness: 0.91)
      ZStack {
        Shell().fill(Color(rgb: 0x29314e)).offset(x: w * 0.025, y: h * 0.055)
        Shell().fill(
          LinearGradient(
            colors: [Color(rgb: 0xe4edff), Color(rgb: 0x8e9ec1), Color(rgb: 0x586184)],
            startPoint: .topLeading, endPoint: .bottomTrailing)
        )
        .overlay { Shell().stroke(.white.opacity(0.55), lineWidth: w * 0.006) }
        HStack {
          ForEach(0..<2) { i in
            if i == 1 { Spacer() }
            VStack(spacing: h * 0.04) {
              ForEach(0..<5) { _ in
                Capsule().fill(.black.opacity(0.3)).frame(width: w * 0.105, height: h * 0.025)
                  .shadow(color: .white.opacity(0.55), radius: 0, y: 1)
              }
            }
          }
        }.padding(.horizontal, w * 0.023)
        ZStack {
          LinearGradient(
            colors: [Color(rgb: 0x111b47), tint], startPoint: .top, endPoint: .bottomTrailing)
          HStack(spacing: w * 0.014) {
            ForEach([0xff805a, 0xffce71, 0x84f2db], id: \.self) { c in
              Rectangle().fill(Color(rgb: c)).frame(width: w * 0.055)
            }
          }.rotationEffect(.degrees(28)).scaleEffect(1.7).offset(x: -w * 0.18)
          Text("64").font(.system(size: w * 0.32, weight: .black, design: .rounded).italic())
            .tracking(-w * 0.023).foregroundStyle(.white).shadow(
              color: .black.opacity(0.32), radius: 2, y: 3
            )
            .offset(x: w * 0.045)
        }
        .frame(width: w * 0.63, height: h * 0.61)
        .clipShape(.rect(cornerRadius: w * 0.033))
        .overlay {
          RoundedRectangle(cornerRadius: w * 0.033).strokeBorder(
            .black.opacity(0.45), lineWidth: w * 0.012)
        }
        .offset(y: h * 0.025)
        Image(systemName: "arrowtriangle.down.fill").font(.system(size: w * 0.045))
          .foregroundStyle(.black.opacity(0.4)).offset(y: h * 0.411)
      }
    }.aspectRatio(1.47, contentMode: .fit).accessibilityHidden(true)
  }
}
