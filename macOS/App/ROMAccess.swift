import Foundation
import Security

// Retain one balanced scope per selection, including while the background cover
// queue and the player start up. A disconnected volume keeps its bookmark.
final class ROMAccess {
  private struct Grant: Codable {
    var data: Data
    let directory: Bool
  }

  private let file: URL
  private var grants: [String: Grant]
  private var active: [String: URL] = [:]
  private let sandboxed: Bool
  private var dirty = false

  init(store: URL) throws {
    file = store.deletingPathExtension().appendingPathExtension("access.json")
    sandboxed =
      SecTaskCreateFromSelf(nil).flatMap {
        SecTaskCopyValueForEntitlement($0, "com.apple.security.app-sandbox" as CFString, nil)
          as? Bool
      } == true
    grants =
      FileManager.default.fileExists(atPath: file.path)
      ? try JSONDecoder().decode([String: Grant].self, from: Data(contentsOf: file)) : [:]
  }

  deinit {
    for url in active.values { url.stopAccessingSecurityScopedResource() }
  }

  private func bookmark(_ url: URL) throws -> Data {
    try url.bookmarkData(
      options: sandboxed
        ? [.withSecurityScope, .securityScopeAllowOnlyReadAccess] : [.withoutImplicitSecurityScope],
      includingResourceValuesForKeys: nil, relativeTo: nil)
  }

  func select(_ url: URL) throws {
    let key = url.resolvingSymlinksInPath().standardizedFileURL.path
    let scoped = url.startAccessingSecurityScopedResource()
    do {
      let directory = try url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory == true
      grants[key] = Grant(data: try bookmark(url), directory: directory)
      if scoped {
        active.updateValue(url, forKey: key)?.stopAccessingSecurityScopedResource()
      }
      dirty = true
    } catch {
      if scoped { url.stopAccessingSecurityScopedResource() }
      throw error
    }
  }

  private func contains(_ path: String, root: String) -> Bool {
    path == root
      || (grants[root]?.directory == true && path.hasPrefix(root == "/" ? "/" : root + "/"))
  }

  private func resolve(_ data: Data, stale: inout Bool) throws -> URL {
    try URL(
      resolvingBookmarkData: data,
      options: sandboxed
        ? [.withSecurityScope, .withoutUI, .withoutMounting] : [.withoutUI, .withoutMounting],
      relativeTo: nil, bookmarkDataIsStale: &stale)
  }

  private func restoreGrant(_ key: String) -> String? {
    guard var grant = grants[key] else { return nil }
    var stale = false
    guard var url = try? resolve(grant.data, stale: &stale), url.isFileURL else { return nil }
    var scoped = url.startAccessingSecurityScopedResource()
    if stale {
      // A stale grant on a moved resource can allow writing until released.
      // Use it only to renew. Never retain it for discovery or player launch.
      let renewed = try? bookmark(url)
      if scoped { url.stopAccessingSecurityScopedResource() }
      guard let renewed, let fresh = try? resolve(renewed, stale: &stale),
        !stale, fresh.isFileURL
      else { return nil }
      url = fresh
      scoped = fresh.startAccessingSecurityScopedResource()
      grant.data = renewed
      grants[key] = grant
      dirty = true
    }
    let resolved = url.resolvingSymlinksInPath().standardizedFileURL.path
    if scoped {
      active.updateValue(url, forKey: resolved)?.stopAccessingSecurityScopedResource()
    } else if sandboxed && !FileManager.default.isReadableFile(atPath: url.path) {
      return nil
    }
    return resolved
  }

  func restore(_ games: inout [Game], covers: URL) throws {
    // Prefer an explicit single-file selection to a broader folder grant.
    for key in grants.keys.sorted(by: { $0.count > $1.count }) {
      guard let resolved = restoreGrant(key), key != resolved else { continue }
      grants[resolved] = grants[key]
      dirty = true
      for index in games.indices where contains(games[index].url.path, root: key) {
        let old = games[index].url
        let target = URL(filePath: resolved + old.path.dropFirst(key.count)).standardizedFileURL
        guard contains(target.path, root: resolved),
          !games.contains(where: { $0.url == target })
        else { continue }
        try CoverArt.preserveCustom(from: old, to: target, in: covers)
        games[index].url = target
      }
    }
  }

  func persist(for games: [Game]) throws {
    for key in Array(grants.keys) where !games.contains(where: { contains($0.url.path, root: key) })
    {
      grants.removeValue(forKey: key)
      active.removeValue(forKey: key)?.stopAccessingSecurityScopedResource()
      dirty = true
    }
    guard dirty else { return }
    try JSONEncoder().encode(grants).write(to: file, options: .atomic)
    dirty = false
  }
}

// The sandbox cannot infer consent to read a previous app's support directory.
// Only import known data files. Never follow links or overwrite either copy.
enum PreviousData {
  static func readLibrary(_ url: URL) throws -> [Game] {
    let games = try JSONDecoder().decode([Game].self, from: Data(contentsOf: url))
    guard games.allSatisfy({ $0.url.isFileURL && ($0.url.host ?? "").isEmpty }) else {
      throw CocoaError(.fileReadCorruptFile)
    }
    return games
  }

  static func importFiles(from source: URL, into root: URL) throws -> (games: [Game], count: Int) {
    let fm = FileManager.default
    guard source.resolvingSymlinksInPath().path != root.resolvingSymlinksInPath().path else {
      throw CocoaError(.fileWriteFileExists)
    }
    func plain(_ file: URL, directory: Bool = false) throws -> Bool {
      guard fm.fileExists(atPath: file.path) else { return false }
      let flags = try file.resourceValues(forKeys: [
        .isRegularFileKey, .isDirectoryKey, .isSymbolicLinkKey,
      ])
      return flags.isSymbolicLink != true
        && (directory ? flags.isDirectory : flags.isRegularFile) == true
    }
    let library = source.appending(path: "Library.json")
    let games = try plain(library) ? readLibrary(library) : []
    var count = 0
    let formats = [
      "saves": ["eep", "sra", "fla", "mpk", "img", "romsave"],
      "states": (0...9).map { "state\($0)" },
      "Covers": ["png"],
    ]
    for (name, extensions) in formats {
      let folder = source.appending(path: name)
      guard try plain(folder, directory: true) else { continue }
      let destination = root.appending(path: name)
      try fm.createDirectory(at: destination, withIntermediateDirectories: true)
      guard try plain(destination, directory: true) else {
        throw CocoaError(.fileWriteNoPermission)
      }
      for file in try fm.contentsOfDirectory(
        at: folder, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])
      {
        guard extensions.contains(file.pathExtension.lowercased()), try plain(file) else {
          continue
        }
        let final = destination.appending(path: file.lastPathComponent)
        if fm.fileExists(atPath: final.path) { continue }
        let staging = destination.appending(path: ".import-" + UUID().uuidString)
        defer { try? fm.removeItem(at: staging) }
        try fm.copyItem(at: file, to: staging)
        try fm.moveItem(at: staging, to: final)
        count += 1
      }
    }
    return (games, count)
  }
}
