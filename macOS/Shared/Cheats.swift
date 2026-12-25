import Foundation

struct CheatEntry: Decodable, Sendable, Identifiable {
  var id = ""
  let note: String
  let data: [String]
  let options: [String: String]?
  enum CodingKeys: String, CodingKey { case note, data, options }

  var custom: Bool { id.hasPrefix("Custom\\") }
  // The database uses the original emulator's F9 binding in a few labels.
  // Preserve the exact key for legacy selections and only translate the display.
  private var displayName: String { custom ? id : id.replacing("F9", with: "⌘G") }
  var title: String { String(displayName.split(separator: "\\").last ?? Substring(id)) }
  var category: String {
    displayName.split(separator: "\\").dropLast().joined(separator: " › ")
  }
  var label: String { category.isEmpty ? title : "\(category) › \(title)" }
  var choices: [String] {
    (options ?? [:]).keys.sorted { $0.localizedStandardCompare($1) == .orderedAscending }
  }
  var needsButton: Bool { data.contains { $0.hasPrefix("88") || $0.hasPrefix("89") } }
  var instructions: String {
    let hint = needsButton ? "Use the GameShark button in Pause → Cheats or press ⌘G." : ""
    return [note.replacing("F9", with: "⌘G").trimmingCharacters(in: .whitespacesAndNewlines), hint]
      .filter { !$0.isEmpty }.joined(separator: "\n")
  }
}

enum CheatIssue: LocalizedError {
  case cartridge, noID, duplicate, invalidName
  case invalidCode(Int)
  case count, profile
  var errorDescription: String? {
    switch self {
    case .cartridge: "Can’t read this cartridge. Use Locate Game to restore access."
    case .noID: "This cartridge has no usable checksums. Cartello can’t safely match cheats to it."
    case .duplicate: "You already have a custom cheat with this name."
    case .invalidName: "Choose a name of up to 80 characters without backslashes or line breaks."
    case .count: "Enter 1 to 128 GameShark lines."
    case .invalidCode(let line):
      "Check line \(line). Use a supported code and a valid memory address."
    case .profile: "Couldn’t read the cheat settings. The original file has been kept."
    }
  }
}

struct CheatBook: Sendable {
  typealias Selection = [String: String?]
  struct Profile: Codable, Equatable, Sendable {
    var selected = Selection()
    var custom = [String: [String]]()
  }
  private struct Legacy: Decodable { let cheats: [String: Selection]? }

  let identifier: String
  private let file: URL
  private(set) var entries: [CheatEntry]
  private(set) var profile: Profile
  var count: Int { profile.selected.count }
  var hasButton: Bool { entries.contains { $0.needsButton && enabled($0) } }

  static var config: URL {
    if let test = ProcessInfo.processInfo.environment["CARTELLO_TEST_DATA"] {
      return URL(filePath: test).appending(path: "config")
    }
    if let folder = Bundle.main.executableURL?.deletingLastPathComponent(),
      FileManager.default.fileExists(atPath: folder.appending(path: "portable.txt").path)
    {
      return folder.appending(path: "portable_data/config")
    }
    return URL.applicationSupportDirectory.appending(path: "Cartello")
  }

  // CartelloPlayer is a helper executable in Contents/MacOS, not its own bundle.
  static var resources: URL {
    Bundle.main.executableURL!.deletingLastPathComponent().deletingLastPathComponent()
      .appending(path: "Resources/Cheats")
  }

  init(identifier: String, config: URL = Self.config, resources: URL = Self.resources) throws {
    guard identifier.utf8.count == 22,
      identifier.range(of: #"^[0-9A-F]{8}-[0-9A-F]{8}-C:[0-9A-F]{2}$"#, options: .regularExpression)
        != nil,
      !identifier.hasPrefix("00000000-00000000-")
    else { throw CheatIssue.noID }
    self.identifier = identifier
    let name = identifier.replacing(":", with: "") + ".json"
    file = config.appending(path: "Cheats").appending(path: name)
    let decoder = JSONDecoder()
    func optional<T: Decodable>(_ type: T.Type, at url: URL) throws -> T? {
      do {
        return try decoder.decode(type, from: Data(contentsOf: url))
      } catch CocoaError.fileReadNoSuchFile {
        return nil
      }
    }
    let catalog =
      try optional([String: CheatEntry].self, at: resources.appending(path: name)) ?? [:]
    var current: Profile
    do {
      if let stored = try optional(Profile.self, at: file) {
        current = stored
      } else {
        let legacy = try optional(Legacy.self, at: config.appending(path: "cheats.json"))
        current = Profile(selected: legacy?.cheats?[identifier] ?? [:])
      }
    } catch { throw CheatIssue.profile }
    var all = catalog
    for (key, lines) in current.custom {
      guard key.hasPrefix("Custom\\"), all[key] == nil,
        (try? Self.codes(lines.joined(separator: "\n"))) == lines
      else { throw CheatIssue.profile }
      all[key] = CheatEntry(note: "", data: lines, options: nil)
    }
    current.selected = current.selected.filter { key, value in
      guard let entry = all[key] else { return false }
      if let options = entry.options { return value.flatMap { options[$0] } != nil }
      return value == nil
    }
    profile = current
    entries = all.map { key, entry in
      var named = entry
      named.id = key
      return named
    }.sorted(by: Self.order)
  }

  private static func order(_ a: CheatEntry, _ b: CheatEntry) -> Bool {
    if a.custom != b.custom { return a.custom }
    let group = a.category.localizedStandardCompare(b.category)
    if group != .orderedSame { return group == .orderedAscending }
    return a.title.localizedStandardCompare(b.title) == .orderedAscending
  }

  func enabled(_ entry: CheatEntry) -> Bool { profile.selected.keys.contains(entry.id) }
  func option(_ entry: CheatEntry) -> String? { profile.selected[entry.id] ?? nil }

  mutating func select(_ entry: CheatEntry, on: Bool, option: String? = nil) {
    guard on else {
      profile.selected.removeValue(forKey: entry.id)
      return
    }
    if let choices = entry.options {
      guard let option = option ?? self.option(entry), choices[option] != nil else { return }
      profile.selected.updateValue(option, forKey: entry.id)
    } else {
      // JSON null means enabled without a parameter. A missing key means off.
      profile.selected.updateValue(nil, forKey: entry.id)
    }
  }

  mutating func disableAll() { profile.selected.removeAll() }

  mutating func remove(_ entry: CheatEntry) {
    guard entry.custom else { return }
    profile.selected.removeValue(forKey: entry.id)
    profile.custom.removeValue(forKey: entry.id)
    entries.removeAll { $0.id == entry.id }
  }

  mutating func saveCustom(name: String, text: String, replacing old: CheatEntry? = nil) throws {
    let title = name.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !title.isEmpty, title.count <= 80, !title.contains("\\"),
      !title.contains(where: \.isNewline)
    else { throw CheatIssue.invalidName }
    let key = "Custom\\" + title
    guard
      !entries.contains(where: {
        $0.id != old?.id && $0.id.caseInsensitiveCompare(key) == .orderedSame
      })
    else { throw CheatIssue.duplicate }
    let lines = try Self.codes(text)
    let wasEnabled = old.map(enabled) ?? false
    if let old { remove(old) }
    let entry = CheatEntry(id: key, note: "", data: lines, options: nil)
    profile.custom[key] = lines
    entries.append(entry)
    entries.sort(by: Self.order)
    if wasEnabled { select(entry, on: true) }
  }

  static func codes(_ text: String) throws -> [String] {
    let rows = text.split(whereSeparator: \.isNewline)
    guard (1...128).contains(rows.count) else { throw CheatIssue.count }
    var lines: [String] = []
    var repeatOffset: Int?
    var conditional = false
    for (index, row) in rows.enumerated() {
      let parts = row.split(whereSeparator: \.isWhitespace)
      guard parts.count == 2, parts[0].count == 8, parts[1].count == 4,
        parts.allSatisfy({ $0.allSatisfy(\.isHexDigit) }),
        let word = Int(parts[0], radix: 16), UInt16(parts[1], radix: 16) != nil
      else { throw CheatIssue.invalidCode(index + 1) }
      let kind = word >> 24
      let address = word & 0xFFFFFF
      if kind == 0x50 {
        let count = (address >> 8) & 255
        guard count > 0, repeatOffset == nil else { throw CheatIssue.invalidCode(index + 1) }
        repeatOffset = (count - 1) * (address & 255)
      } else {
        conditional = (0xD0...0xD3).contains(kind)
        guard
          conditional && repeatOffset == nil
            || [0x80, 0x81, 0x88, 0x89, 0xA0, 0xA1].contains(kind),
          address + (repeatOffset ?? 0) + (kind & 1) < 0x800000
        else { throw CheatIssue.invalidCode(index + 1) }
        repeatOffset = nil
      }
      lines.append(parts.joined(separator: " ").uppercased())
    }
    guard !conditional && repeatOffset == nil else { throw CheatIssue.invalidCode(rows.count) }
    return lines
  }

  func save() throws {
    let encoder = JSONEncoder()
    encoder.outputFormatting = .sortedKeys
    try FileManager.default.createDirectory(
      at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
    try encoder.encode(profile).write(to: file, options: .atomic)
  }
}
