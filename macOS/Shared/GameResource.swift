import Foundation

// Send a fresh implicit, short-lived grant down the private command pipe.
// Never put a persistent app bookmark in argv, the environment or a log.
enum GameResource {
  static let lengthKey = "CARTELLO_BOOKMARK_LENGTH"
  static let maximum = 64 * 1024

  static func transfer(_ url: URL) throws -> Data {
    let bytes = try url.bookmarkData(
      options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
    guard (1...maximum).contains(bytes.count) else { throw CocoaError(.fileReadTooLarge) }
    return bytes
  }

  static func receive(path: String, length: String?, input: FileHandle) throws -> URL {
    // Standalone diagnostics use a path inside their own authorized test directory.
    guard let length else { return URL(filePath: path) }
    guard let size = Int(length), (1...maximum).contains(size) else {
      throw CocoaError(.fileReadCorruptFile)
    }
    var bytes = Data()
    while bytes.count < size {
      guard let part = try input.read(upToCount: size - bytes.count), !part.isEmpty
      else { throw CocoaError(.fileReadCorruptFile) }
      bytes.append(part)
    }
    var stale = false
    let url = try URL(
      resolvingBookmarkData: bytes, options: [.withoutUI, .withoutMounting],
      relativeTo: nil, bookmarkDataIsStale: &stale)
    guard url.isFileURL,
      url.standardizedFileURL.path == URL(filePath: path).standardizedFileURL.path,
      FileManager.default.isReadableFile(atPath: url.path)
    else { throw CocoaError(.fileReadNoPermission) }
    return url
  }
}
