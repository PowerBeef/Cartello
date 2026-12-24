import AppKit

enum GameScreenshots {
  static var directory: URL {
    let root: URL
    if let test = ProcessInfo.processInfo.environment["CARTELLO_TEST_DATA"] {
      root = URL(filePath: test).appending(path: "data")
    } else if let folder = Bundle.main.executableURL?.deletingLastPathComponent(),
      FileManager.default.fileExists(atPath: folder.appending(path: "portable.txt").path)
    {
      root = folder.appending(path: "portable_data/data")
    } else {
      root = URL.applicationSupportDirectory.appending(path: "Cartello")
    }
    return root.appending(path: "Screenshots", directoryHint: .isDirectory)
  }

  @MainActor static func show() {
    do {
      try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
      NSWorkspace.shared.open(directory)
    } catch {
      NSApp.presentError(error)
    }
  }

  // VI scanout stores coverage in alpha. Export opaque RGB without overlays.
  static func save(
    _ pixels: Data, width: Int, height: Int, title: String, widescreen: Bool,
    folder: URL = directory
  ) throws -> URL {
    guard width > 0, height > 0, width <= 16384, height <= 16384,
      pixels.count == width * height * 4,
      let color = CGColorSpace(name: CGColorSpace.sRGB),
      let provider = CGDataProvider(data: pixels as CFData),
      let image = CGImage(
        width: width, height: height, bitsPerComponent: 8,
        bitsPerPixel: 32, bytesPerRow: width * 4,
        space: color,
        bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue),
        provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    else { throw CocoaError(.fileWriteUnknown) }

    // VI pixels need not be square. Match the player's viewport without
    // discarding either dimension of the original scanout.
    let (x, y) = widescreen ? (16, 9) : (4, 3)
    let scale = max((width + x - 1) / x, (height + y - 1) / y)
    let size = CGSize(width: scale * x, height: scale * y)
    guard scale * x * scale * y <= 64 * 1024 * 1024,
      let context = CGContext(
        data: nil, width: scale * x, height: scale * y, bitsPerComponent: 8,
        bytesPerRow: 0, space: color, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
    else { throw CocoaError(.fileWriteUnknown) }
    context.interpolationQuality = .none
    context.draw(image, in: CGRect(origin: .zero, size: size))
    guard let frame = context.makeImage(),
      let png = NSBitmapImageRep(cgImage: frame).representation(using: .png, properties: [:])
    else { throw CocoaError(.fileWriteUnknown) }
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    var name = String(
      title.replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: ":", with: "-")
        .drop(while: { $0 == "." || $0.isWhitespace }).prefix(80))
    while name.utf8.count > 160 { name.removeLast() }
    let stamp = Date.now.ISO8601Format().replacingOccurrences(of: ":", with: "-")
    let file = folder.appending(
      component: "\(name.isEmpty ? "Cartello" : name) \(stamp) \(UUID().uuidString.prefix(6)).png")
    try png.write(to: file, options: .withoutOverwriting)
    return file
  }
}
