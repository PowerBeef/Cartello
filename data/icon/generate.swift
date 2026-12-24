// Cartello's cartridge mark. Run generate.sh on macOS to refresh all platforms.
import AppKit

func color(_ rgb: Int) -> CGColor {
  CGColor(
    srgbRed: CGFloat((rgb >> 16) & 255) / 255,
    green: CGFloat((rgb >> 8) & 255) / 255,
    blue: CGFloat(rgb & 255) / 255, alpha: 1)
}

func icon(_ size: Int, adaptive: Bool = false) -> Data {
  let space = CGColorSpace(name: CGColorSpace.sRGB)!
  let ctx = CGContext(
    data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0, space: space,
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
  let unit = CGFloat(size) / 1024
  ctx.translateBy(x: 0, y: CGFloat(size))
  ctx.scaleBy(x: unit, y: -unit)

  func rect(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: CGFloat) -> CGPath {
    CGPath(
      roundedRect: CGRect(x: x, y: y, width: w, height: h), cornerWidth: r, cornerHeight: r,
      transform: nil)
  }
  func paint(_ shape: CGPath, _ shades: Int...) {
    let box = shape.boundingBox
    ctx.saveGState()
    ctx.addPath(shape)
    if shades.count == 1 {
      ctx.setFillColor(color(shades[0]))
      ctx.fillPath()
    } else {
      ctx.clip()
      let gradient = CGGradient(
        colorsSpace: space, colors: shades.map(color) as CFArray, locations: nil)!
      ctx.drawLinearGradient(
        gradient, start: CGPoint(x: box.midX, y: box.minY),
        end: CGPoint(x: box.midX, y: box.maxY), options: [])
    }
    ctx.restoreGState()
  }

  if adaptive {
    ctx.translateBy(x: 112, y: 112)
    ctx.scaleBy(x: 800 / 1024, y: 800 / 1024)
  } else {
    paint(rect(54, 54, 916, 916, 212), 0x506184, 0x172542, 0x080D1C)
    paint(rect(60, 60, 904, 900, 206), 0x253A5E, 0x101A34, 0x070E20)
  }
  // Recessed connector and gold contacts.
  paint(rect(278, 671, 468, 145, 38), 0x092C3A, 0x466575)
  paint(rect(301, 693, 422, 104, 18), 0x0B172A)
  for i in 0..<9 {
    paint(rect(320 + CGFloat(i * 44), 738, 32, 48, 6), 0xC87536, 0xFFDB79)
  }
  let shell = CGMutablePath()
  shell.move(to: CGPoint(x: 180, y: 372))
  shell.addQuadCurve(to: CGPoint(x: 242, y: 310), control: CGPoint(x: 180, y: 310))
  shell.addLine(to: CGPoint(x: 273, y: 310))
  shell.addLine(to: CGPoint(x: 273, y: 275))
  shell.addQuadCurve(to: CGPoint(x: 322, y: 218), control: CGPoint(x: 273, y: 227))
  shell.addQuadCurve(to: CGPoint(x: 702, y: 218), control: CGPoint(x: 512, y: 177))
  shell.addQuadCurve(to: CGPoint(x: 751, y: 275), control: CGPoint(x: 751, y: 227))
  shell.addLine(to: CGPoint(x: 751, y: 310))
  shell.addLine(to: CGPoint(x: 782, y: 310))
  shell.addQuadCurve(to: CGPoint(x: 844, y: 372), control: CGPoint(x: 844, y: 310))
  shell.addLine(to: CGPoint(x: 844, y: 666))
  shell.addQuadCurve(to: CGPoint(x: 780, y: 730), control: CGPoint(x: 844, y: 730))
  shell.addLine(to: CGPoint(x: 244, y: 730))
  shell.addQuadCurve(to: CGPoint(x: 180, y: 666), control: CGPoint(x: 180, y: 730))
  shell.closeSubpath()
  ctx.saveGState()
  ctx.translateBy(x: 0, y: 22)
  paint(shell, 0x0E8184, 0x035870)
  ctx.restoreGState()
  paint(shell, 0xC4FFF2, 0x50E8CD, 0x12B9AF)
  for x: CGFloat in [211, 764] {
    for y: CGFloat in [405, 447, 489] {
      paint(rect(x, y + 4, 49, 17, 8), 0x90F2D7)
      paint(rect(x, y, 49, 17, 8), 0x087B83, 0x27B7AD)
    }
  }
  paint(rect(293, 266, 438, 406, 70), 0x168688, 0x78F4D7)
  paint(rect(301, 275, 422, 388, 64), 0x1D3353, 0x0B1731)
  // A single open ring retains the C shape at toolbar sizes.
  let letter = CGMutablePath()
  letter.addArc(
    center: CGPoint(x: 516, y: 469), radius: 112,
    startAngle: .pi / 4, endAngle: 7 * .pi / 4, clockwise: false)
  paint(
    letter.copy(strokingWithWidth: 69, lineCap: .butt, lineJoin: .round, miterLimit: 1),
    0xFFFFFF, 0xD8FFEF)
  paint(rect(566, 442, 54, 54, 15), 0xFFD879, 0xFFA340)
  return NSBitmapImageRep(cgImage: ctx.makeImage()!).representation(using: .png, properties: [:])!
}

for size in [128, 256, 512, 1024] {
  let name = size == 1024 ? "cartello.png" : "cartello_\(size)x\(size).png"
  try icon(size).write(to: URL(filePath: name))
}
// A 256px PNG in an ICO container.
let png = icon(256)
var ico = Data([0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0])
for n in [png.count, 22] {
  withUnsafeBytes(of: UInt32(n).littleEndian) { ico.append(contentsOf: $0) }
}
try (ico + png).write(to: URL(filePath: "icon.ico"))
let res = "../../android-project/app/src/main/res"
for (density, size) in ["mdpi": 108, "hdpi": 162, "xhdpi": 216, "xxhdpi": 324, "xxxhdpi": 432] {
  try icon(size, adaptive: true).write(
    to: URL(filePath: "\(res)/mipmap-\(density)/ic_launcher_foreground.png"))
}
