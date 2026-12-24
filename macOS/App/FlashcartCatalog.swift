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
  static func code(in header: Data) -> String? {
    guard header.count >= 64 else { return nil }
    let mask: Int
    switch Array(header.prefix(4)) {
    case [0x80, 0x37, 0x12, 0x40]: mask = 0
    case [0x37, 0x80, 0x40, 0x12]: mask = 1
    case [0x40, 0x12, 0x37, 0x80]: mask = 3
    default: return nil
    }
    let code = (0x3b...0x3e).map { header[header.startIndex + ($0 ^ mask)] }
    return String(decoding: code, as: UTF8.self)
  }

  static func read(_ game: URL) -> String? {
    guard game.isFileURL,
      (try? game.resourceValues(forKeys: [.isRegularFileKey]))?.isRegularFile == true
    else { return nil }
    if ["zip", "7z"].contains(game.pathExtension.lowercased()) {
      // Choose just one member. Concatenating files could turn a truncated header into a match.
      guard let suffix = stream(["-tf", game.path], read: firstExtension) else { return nil }
      return stream(["-xqOf", game.path, "*." + suffix], read: readHeader)
    }
    guard let file = try? FileHandle(forReadingFrom: game) else { return nil }
    defer { try? file.close() }
    return try? readHeader(file)
  }

  private static func readHeader(_ file: FileHandle) throws -> String? {
    var bytes = Data()
    while bytes.count < 64 {
      guard !Task.isCancelled, let part = try file.read(upToCount: 64 - bytes.count), !part.isEmpty
      else { return nil }
      bytes.append(part)
    }
    return code(in: bytes)
  }
  private static func firstExtension(_ pipe: FileHandle) throws -> String? {
    var pending = Data()
    while let part = try pipe.read(upToCount: 8192), !part.isEmpty {
      guard !Task.isCancelled else { return nil }
      pending.append(part)
      while let end = pending.firstIndex(of: 10) {
        let line = pending[..<end]
        if let dot = line.lastIndex(of: 46) {
          let ext = String(decoding: line[(dot + 1)...], as: UTF8.self)
          if ["z64", "v64", "n64", "bin", "Z64", "V64", "N64", "BIN"].contains(ext) { return ext }
        }
        pending.removeSubrange(...end)
      }
      if pending.count > 65536 { return nil }
    }
    return nil
  }

  // Only stdout is read. No shell or extraction into the filesystem.
  private static func stream<T>(_ arguments: [String], read: (FileHandle) throws -> T?) -> T? {
    let pipe = Pipe()
    let process = Process()
    process.executableURL = URL(filePath: "/usr/bin/tar")
    process.arguments = arguments
    process.standardInput = FileHandle.nullDevice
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
