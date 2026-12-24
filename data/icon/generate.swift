// Run generate.sh to place Cartello's supplied artwork in the Mac and README icon frames.
import AppKit
import ImageIO

let source = URL(filePath: "artwork.jpg")
guard let file = CGImageSourceCreateWithURL(source as CFURL, nil),
  let artwork = CGImageSourceCreateImageAtIndex(file, 0, nil),
  artwork.width == artwork.height, artwork.width >= 1024
else {
  throw CocoaError(.fileReadCorruptFile, userInfo: [NSFilePathErrorKey: source.path])
}

func exportIcon(to filename: String, pixels: Int, inset: Int) throws {
  let output = URL(filePath: filename)
  let space = CGColorSpace(name: CGColorSpace.sRGB)!
  guard
    let canvas = CGContext(
      data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0, space: space,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
  else { throw CocoaError(.fileWriteUnknown) }

  let side = CGFloat(pixels - 2 * inset)
  let frame = CGRect(x: CGFloat(inset), y: CGFloat(inset), width: side, height: side)
  // Follow the outer curve of the glass housing. Leave the canvas outside it clear.
  let radius = side * 0.2
  canvas.addPath(
    CGPath(roundedRect: frame, cornerWidth: radius, cornerHeight: radius, transform: nil))
  canvas.clip()
  canvas.interpolationQuality = .high
  canvas.draw(artwork, in: frame)

  guard let image = canvas.makeImage(),
    let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
  else { throw CocoaError(.fileWriteUnknown) }
  try png.write(to: output, options: .atomic)
}

// The Dock icon has an 824-pixel face. The project mark fills its own frame.
try exportIcon(to: "cartello.png", pixels: 1024, inset: 100)
try exportIcon(to: "cartello_256x256.png", pixels: 256, inset: 0)
