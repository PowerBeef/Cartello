import Foundation

enum UpdatePolicy {
  static let releases = "https://github.com/PowerBeef/Cartello/releases"
  static let archive = "Cartello-macOS-arm64.zip"

  // Only accept stable vMAJOR.MINOR.PATCH tags. A larger CI build number
  // alone must never move someone to an older or experimental release.
  static func components(_ version: String) -> [Int]? {
    let parts = version.split(separator: ".", omittingEmptySubsequences: false)
    guard parts.count == 3, version.utf8.count <= 32 else { return nil }
    let numbers = parts.compactMap { Int($0) }
    guard numbers.map(String.init).joined(separator: ".") == version,
      numbers.count == 3, numbers.allSatisfy({ $0 >= 0 })
    else { return nil }
    return numbers
  }

  // Keep all three components for comparisons, tags and download URLs.
  static func displayVersion(_ version: String) -> String {
    guard components(version)?.last == 0 else { return version }
    return String(version.dropLast(2))
  }

  static func newer(_ candidate: String, than current: String) -> Bool {
    guard let old = components(current), let new = components(candidate) else { return false }
    return old.lexicographicallyPrecedes(new)
  }

  static func accepts(_ url: URL?, version: String, current: String) -> Bool {
    newer(version, than: current)
      && url?.absoluteString == "\(releases)/download/v\(version)/\(archive)"
  }

  static func delay(since last: Date?, now: Date = .now, failed: Bool) -> TimeInterval {
    guard let last, last <= now else { return 0 }
    return max(0, (failed ? 3600 : 86400) - now.timeIntervalSince(last))
  }

  // Source builds have no release signing identity. Report available versions
  // without trusting GitHub metadata to provide an executable or a download URL.
  static func publicRelease(_ data: Data, status: Int, current: String) throws -> String? {
    struct Release: Decodable {
      struct Asset: Decodable { let name: String }
      let tagName: String
      let prerelease: Bool
      let draft: Bool
      let assets: [Asset]
    }
    if status == 404 { return nil }  // No stable release yet.
    guard status == 200 else { throw URLError(.badServerResponse) }
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    let release = try decoder.decode(Release.self, from: data)
    guard !release.draft, !release.prerelease, release.tagName.hasPrefix("v"),
      release.assets.contains(where: { $0.name == archive })
    else { return nil }
    let version = String(release.tagName.dropFirst())
    return newer(version, than: current) ? version : nil
  }

  static func latest(current: String) async throws -> String? {
    let config = URLSessionConfiguration.ephemeral
    config.httpShouldSetCookies = false
    config.urlCredentialStorage = nil
    config.timeoutIntervalForResource = 20
    let session = URLSession(configuration: config)
    defer { session.finishTasksAndInvalidate() }
    let endpoint = URL(string: "https://api.github.com/repos/PowerBeef/Cartello/releases/latest")!
    var request = URLRequest(url: endpoint)
    request.setValue("Cartello/\(current)", forHTTPHeaderField: "User-Agent")
    let (data, response) = try await session.data(for: request)
    guard let http = response as? HTTPURLResponse, http.url == endpoint else {
      throw URLError(.badServerResponse)
    }
    return try publicRelease(data, status: http.statusCode, current: current)
  }
}
