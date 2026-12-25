import AppKit
import Sparkle

// An ad hoc app with a throwaway bundle ID, preference domain and library.
@main @MainActor
enum UpdateProbe {
  static func main() async throws {
    NSApplication.shared.setActivationPolicy(.prohibited)
    let library = Library(
      store: Bundle.main.bundleURL.deletingLastPathComponent()
        .appending(path: "Library.json"))
    let updates = SoftwareUpdates()
    guard updates.enabled, updates.trusted, library.canUpdate else { exit(1) }

    library.reviewingUpdate = true
    updates.check(in: library, manual: false)
    guard !updates.checking else { exit(2) }
    library.reviewingUpdate = false
    if CommandLine.arguments[1] == "new" {
      let task = Task { await updates.schedule(in: library) }
      try await Task.sleep(for: .seconds(4))
      task.cancel()
    } else {
      updates.check(in: library, manual: false)
    }
    for _ in 0..<150 {
      if !updates.checking { break }
      try await Task.sleep(for: .milliseconds(100))
    }
    guard !updates.checking, updates.lastCheck != nil else { exit(3) }
    switch CommandLine.arguments[1] {
    case "new":
      guard updates.available == "1.0.1", !updates.failed else { exit(4) }
      updates.later()
      guard updates.available == nil else { exit(5) }
    case "current":
      guard updates.available == nil, !updates.failed else { exit(6) }
    default:
      guard updates.available == nil, updates.failed else { exit(7) }
    }
  }
}
