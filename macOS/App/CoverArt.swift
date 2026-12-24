import CryptoKit
import Foundation
import ImageIO
import UniformTypeIdentifiers

enum CoverPreferences {
  static let downloads = "automaticCoverDownloads"
}

struct GameCover: Sendable {
  enum Source: Equatable {
    case custom
    case flashcart(FlashcartCatalog.Front)
  }
  let image: CGImage
  let source: Source

  var detail: String {
    switch source {
    case .custom: return "Custom cover"
    case .flashcart(let front):
      return front.code.count == 4 ? "n64-tools · Regional cover" : "n64-tools · Shared cover"
    }
  }
}

actor CoverArt {
  typealias Download = @Sendable (URL) async throws -> Data
  static let shared = CoverArt(
    custom: URL.applicationSupportDirectory.appending(path: "Cartello/Covers"),
    cache: URL.cachesDirectory.appending(path: "Cartello/Covers"))

  private struct Stamp: Equatable {
    let modified: Date
    let size: Int
    init?(_ url: URL) {
      // The library keeps URLs across imports. Foundation may cache their metadata even
      // after an atomic replacement, so always query the current file at the path.
      guard url.isFileURL else { return nil }
      let fresh = URL(filePath: url.path, directoryHint: .notDirectory)
      guard
        let info = try? fresh.resourceValues(forKeys: [
          .contentModificationDateKey, .fileSizeKey, .isRegularFileKey,
        ]),
        info.isRegularFile == true, let modified = info.contentModificationDate,
        let size = info.fileSize
      else { return nil }
      self.modified = modified
      self.size = size
    }
  }

  private struct Match {
    let stamp: Stamp
    let front: FlashcartCatalog.Front?
  }

  private let custom: URL
  private let cache: URL
  private let index: FlashcartCatalog?
  private let download: Download
  private final class CachedImage {
    let image: CGImage
    let modified: Date
    init(_ image: CGImage, modified: Date) {
      self.image = image
      self.modified = modified
    }
  }
  private let images = NSCache<NSURL, CachedImage>()
  private var retryAfter: [URL: Date] = [:]
  private var matches: [URL: Match] = [:]

  init(
    custom: URL, cache: URL, index: FlashcartCatalog? = .bundled,
    download: @escaping Download = CoverTransfer.load
  ) {
    self.custom = custom
    self.cache = cache
    self.index = index
    self.download = download
    images.totalCostLimit = 32 * 1024 * 1024
  }

  private static func key(_ url: URL) -> String {
    SHA256.hash(data: Data(url.standardizedFileURL.path.utf8))
      .map { String(format: "%02x", $0) }.joined()
  }

  private func customFile(_ game: URL) -> URL {
    custom.appending(path: Self.key(game) + ".png")
  }

  static func preserveCustom(from source: URL, to destination: URL, in folder: URL) throws {
    let old = folder.appending(path: key(source) + ".png")
    let new = folder.appending(path: key(destination) + ".png")
    let fm = FileManager.default
    if fm.fileExists(atPath: old.path), !fm.fileExists(atPath: new.path) {
      try Data(contentsOf: old).write(to: new, options: .withoutOverwriting)
    }
  }

  // The old stores are disposable cache data. Never enumerate Application Support,
  // user-selected folders, or the new revision-specific n64-tools store.
  func clearPreviousDownloads() {
    let manager = FileManager.default
    guard (try? cache.resourceValues(forKeys: [.isSymbolicLinkKey]))?.isSymbolicLink == false,
      let files = try? manager.contentsOfDirectory(
        at: cache, includingPropertiesForKeys: [.isDirectoryKey, .isSymbolicLinkKey])
    else { return }
    for file in files {
      guard let info = try? file.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey]),
        info.isSymbolicLink == false
      else { continue }
      let name = file.lastPathComponent
      if info.isDirectory == true {
        guard ["Flashcart", "Libretro", "Collections", "Fingerprints"].contains(name) else {
          continue
        }
      } else {
        guard
          (name.hasPrefix("box-NUS-") || name.hasPrefix("label-NUS-"))
            && file.pathExtension == "png"
        else { continue }
      }
      try? manager.removeItem(at: file)
    }
  }

  private func frontFile(_ front: FlashcartCatalog.Front) -> URL {
    cache.appending(path: "n64-tools/" + front.revision).appending(component: front.code + ".png")
  }

  private func match(_ game: URL) -> FlashcartCatalog.Front? {
    guard !Task.isCancelled, let index, let stamp = Stamp(game) else { return nil }
    if let known = matches[game], known.stamp == stamp { return known.front }
    guard let code = CartridgeHeader.read(game), Stamp(game) == stamp else { return nil }
    let front = index.front(for: code)
    matches[game] = Match(stamp: stamp, front: front)
    return front
  }

  func thumbnail(for game: URL) -> GameCover? {
    if let image = read(customFile(game)) { return GameCover(image: image, source: .custom) }
    guard let front = match(game), let image = read(frontFile(front)) else { return nil }
    return GameCover(image: image, source: .flashcart(front))
  }

  func choose(_ selection: URL, for game: URL) throws {
    guard let image = read(selection) else {
      throw CocoaError(.fileReadCorruptFile)
    }
    try save(image, to: customFile(game))
  }

  func reset(_ game: URL) throws {
    let url = customFile(game)
    if FileManager.default.fileExists(atPath: url.path) {
      try FileManager.default.removeItem(at: url)
    }
    images.removeObject(forKey: url as NSURL)
  }

  // One request can fill several library entries. A newly chosen manual cover
  // still wins if the transfer completes after the selection.
  func fetch(_ game: URL) async throws -> [URL] {
    guard !Task.isCancelled, read(customFile(game)) == nil, let front = match(game) else {
      return []
    }
    let file = frontFile(front)
    guard read(file) == nil else { return [] }
    let url = front.remote
    guard (retryAfter[url] ?? .distantPast) <= Date() else { return [] }
    do {
      try Task.checkCancellation()
      let data = try await download(url)
      try Task.checkCancellation()
      guard data.count <= CoverTransfer.limit,
        let source = CGImageSourceCreateWithData(data as CFData, nil),
        CGImageSourceGetType(source) == UTType.png.identifier as CFString,
        let image = Self.decode(source)
      else { throw CocoaError(.fileReadCorruptFile) }
      try save(image, to: file)
      retryAfter[url] = nil
      return matches.compactMap { $0.value.front == front ? $0.key : nil }
    } catch {
      if !Task.isCancelled && (error as? URLError)?.code != .notConnectedToInternet {
        retryAfter[url] = Date().addingTimeInterval(300)
      }
      throw error
    }
  }

  private func read(_ url: URL) -> CGImage? {
    guard let stamp = Stamp(url), stamp.size <= 48 * 1024 * 1024 else { return nil }
    let date = stamp.modified
    if let entry = images.object(forKey: url as NSURL), entry.modified == date {
      return entry.image
    }
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
      let image = Self.decode(source)
    else { return nil }
    images.setObject(
      CachedImage(image, modified: date), forKey: url as NSURL,
      cost: image.bytesPerRow * image.height)
    return image
  }

  private static func decode(_ source: CGImageSource) -> CGImage? {
    guard let info = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
      let w = info[kCGImagePropertyPixelWidth] as? Int,
      let h = info[kCGImagePropertyPixelHeight] as? Int,
      (1...16384).contains(w), (1...16384).contains(h), w * h <= 64_000_000
    else { return nil }
    return CGImageSourceCreateThumbnailAtIndex(
      source, 0,
      [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceThumbnailMaxPixelSize: 800,
        kCGImageSourceCreateThumbnailWithTransform: true,
        kCGImageSourceShouldCacheImmediately: true,
      ] as CFDictionary)
  }

  private func save(_ image: CGImage, to url: URL) throws {
    let data = NSMutableData()
    guard
      let dest = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil)
    else { throw CocoaError(.fileWriteUnknown) }
    CGImageDestinationAddImage(dest, image, nil)
    guard CGImageDestinationFinalize(dest) else { throw CocoaError(.fileWriteUnknown) }
    try FileManager.default.createDirectory(
      at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    try (data as Data).write(to: url, options: .atomic)
    images.removeObject(forKey: url as NSURL)
  }
}

private final class CoverTransfer: NSObject, URLSessionDownloadDelegate {
  static let limit = 16 * 1024 * 1024
  private static let session: URLSession = {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.httpCookieStorage = nil
    configuration.urlCredentialStorage = nil
    configuration.urlCache = nil
    configuration.timeoutIntervalForRequest = 12
    configuration.timeoutIntervalForResource = 35
    configuration.allowsConstrainedNetworkAccess = false
    return URLSession(configuration: configuration)
  }()

  static func load(_ url: URL) async throws -> Data {
    var request = URLRequest(url: url)
    request.setValue("image/png", forHTTPHeaderField: "Accept")
    let (file, response) = try await session.download(for: request, delegate: CoverTransfer())
    defer { try? FileManager.default.removeItem(at: file) }
    guard let http = response as? HTTPURLResponse, http.statusCode == 200,
      http.url == url, http.mimeType == "image/png",
      let bytes = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize, bytes <= limit
    else { throw URLError(.badServerResponse) }
    return try Data(contentsOf: file)
  }

  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping @Sendable (URLRequest?) -> Void
  ) {
    completionHandler(nil)
  }

  func urlSession(
    _ session: URLSession, downloadTask: URLSessionDownloadTask,
    didWriteData bytesWritten: Int64, totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64
  ) {
    if totalBytesWritten > Self.limit || totalBytesExpectedToWrite > Self.limit {
      downloadTask.cancel()
    }
  }

  func urlSession(
    _ session: URLSession, downloadTask: URLSessionDownloadTask,
    didFinishDownloadingTo location: URL
  ) {}
}
