import Foundation
import ImageIO

/// Decode only the display-size thumbnail, off the main actor.
actor CoverArt {
  static let shared = CoverArt()
  private let images = NSCache<NSURL, CGImage>()

  private init() {
    images.totalCostLimit = 32 * 1024 * 1024
  }

  func thumbnail(for game: URL) -> CGImage? {
    if let image = images.object(forKey: game as NSURL) { return image }
    for ext in ["jpg", "png", "jpeg", "heic"] {
      guard !Task.isCancelled else { break }
      let url = game.deletingPathExtension().appendingPathExtension(ext)
      guard FileManager.default.fileExists(atPath: url.path),
        let source = CGImageSourceCreateWithURL(url as CFURL, nil),
        let thumb = CGImageSourceCreateThumbnailAtIndex(
          source, 0,
          [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: 640,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
          ] as CFDictionary)
      else { continue }
      images.setObject(thumb, forKey: game as NSURL, cost: thumb.bytesPerRow * thumb.height)
      return thumb
    }
    return nil
  }
}
