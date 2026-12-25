import Foundation

/// Only front covers from the pinned n64-tools tree can become requests.
struct FlashcartCatalog: Sendable {
  struct Front: Equatable, Sendable {
    let code: String
    let revision: String

    var remote: URL {
      let path = code.map(String.init).joined(separator: "/")
      return URL(
        string:
          "https://raw.githubusercontent.com/n64-tools/n64-flashcart-menu-metadata/\(revision)/metadata/\(path)/boxart_front.png"
      )!
    }
  }

  private struct Index: Decodable {
    let revision: String
    let fronts: Set<String>
  }

  private let index: Index

  static let bundled: Self? = {
    guard let file = Bundle.main.url(forResource: "FrontCovers", withExtension: "json") else {
      return nil
    }
    return try? Self(contentsOf: file)
  }()

  init(contentsOf file: URL) throws {
    let index = try JSONDecoder().decode(Index.self, from: Data(contentsOf: file))
    guard index.revision.count == 40, index.revision.allSatisfy(\.isHexDigit),
      !index.fronts.isEmpty,
      index.fronts.allSatisfy({ (3...4).contains($0.utf8.count) && Self.valid($0) })
    else { throw CocoaError(.fileReadCorruptFile) }
    self.index = index
  }

  private static func valid(_ code: String) -> Bool {
    code.utf8.allSatisfy { (65...90).contains($0) || (48...57).contains($0) }
  }

  func front(for code: String) -> Front? {
    guard code.utf8.count == 4, Self.valid(code) else { return nil }
    // Prefer a region-specific front. Only fall back to a shared file that actually
    // exists in the upstream parent directory, never a guessed regional variant.
    let path = index.fronts.contains(code) ? code : String(code.prefix(3))
    guard index.fronts.contains(path) else { return nil }
    return Front(code: path, revision: index.revision)
  }
}

/// The product code and destination occupy four bytes of the N64 header.
enum CartridgeHeader {
  private static func normalized(_ header: Data) -> [UInt8]? {
    guard header.count >= 64 else { return nil }
    let mask: Int
    switch Array(header.prefix(4)) {
    case [0x80, 0x37, 0x12, 0x40]: mask = 0
    case [0x37, 0x80, 0x40, 0x12]: mask = 1
    case [0x40, 0x12, 0x37, 0x80]: mask = 3
    default: return nil
    }
    return (0..<64).map { header[header.startIndex + ($0 ^ mask)] }
  }

  static func code(in header: Data) -> String? {
    guard let bytes = normalized(header) else { return nil }
    return String(decoding: bytes[0x3b...0x3e], as: UTF8.self)
  }

  static func cheatID(for game: URL) -> String? {
    guard let bytes = header(game, count: 64).flatMap(normalized) else { return nil }
    func hex(_ range: Range<Int>) -> String {
      range.map { String(format: "%02X", bytes[$0]) }.joined()
    }
    return "\(hex(0x10..<0x14))-\(hex(0x14..<0x18))-C:\(hex(0x3e..<0x3f))"
  }

  static func read(_ game: URL) -> String? {
    header(game, count: 64).flatMap(code(in:))
  }

  static func canImport(_ game: URL) -> Bool {
    guard let bytes = header(game, count: 4096) else { return false }
    return [[0x80, 0x37, 0x12, 0x40], [0x37, 0x80, 0x40, 0x12], [0x40, 0x12, 0x37, 0x80]].contains(
      Array(bytes.prefix(4)))
  }

  private static func header(_ game: URL, count: Int) -> Data? {
    let archive = ["zip", "7z"].contains(game.pathExtension.lowercased())
    guard game.isFileURL, !Task.isCancelled,
      let values = try? game.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
      values.isRegularFile == true, let size = values.fileSize,
      size <= (archive ? 512 : 256) * 1024 * 1024
    else { return nil }
    func read(_ file: FileHandle) throws -> Data? {
      var bytes = Data()
      while bytes.count < count {
        guard !Task.isCancelled, let part = try file.read(upToCount: count - bytes.count),
          !part.isEmpty
        else { return nil }
        bytes.append(part)
      }
      return bytes
    }
    if archive {
      guard let suffix = stream(game, ["-tf", "-"], read: firstExtension), !Task.isCancelled else {
        return nil
      }
      return stream(game, ["-xqOf", "-", "*." + suffix], read: read)
    }
    guard size >= count, let input = try? FileHandle(forReadingFrom: game) else { return nil }
    defer { try? input.close() }
    return try? read(input)
  }

  private static func firstExtension(_ pipe: FileHandle) throws -> String? {
    var pending = Data()
    var entries = 0
    while let part = try pipe.read(upToCount: 8192), !part.isEmpty {
      guard !Task.isCancelled else { return nil }
      pending.append(part)
      while let end = pending.firstIndex(of: 10) {
        entries += 1
        guard entries <= 4096 else { return nil }
        let line = pending[..<end]
        if let dot = line.lastIndex(of: 46) {
          let ext = String(decoding: line[(dot + 1)...], as: UTF8.self)
          if ["z64", "v64", "n64", "bin"].contains(ext.lowercased()) { return ext }
        }
        pending.removeSubrange(...end)
      }
      if pending.count > 65536 { return nil }
    }
    return nil
  }

  // Only stdout is read. No shell or extraction into the filesystem.
  private static func stream<T>(_ game: URL, _ arguments: [String], read: (FileHandle) throws -> T?)
    -> T?
  {
    let pipe = Pipe()
    let process = Process()
    process.executableURL = URL(filePath: "/usr/bin/tar")
    process.arguments = arguments
    guard let input = try? FileHandle(forReadingFrom: game) else { return nil }
    defer { try? input.close() }
    process.standardInput = input
    process.standardOutput = pipe
    process.standardError = FileHandle.nullDevice
    do { try process.run() } catch { return nil }
    DispatchQueue.global().asyncAfter(deadline: .now() + 12) { [weak process] in
      if let process, process.isRunning { process.terminate() }
    }
    defer {
      try? pipe.fileHandleForReading.close()
      if process.isRunning { process.terminate() }
      process.waitUntilExit()
    }
    return try? read(pipe.fileHandleForReading)
  }
}
