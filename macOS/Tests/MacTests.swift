import AppKit
import Foundation
import GameController

@main
enum Tests {
  // Graphical tests may run from inside a copy of the app. A test assertion
  // must report a nonzero exit, never an OS crash dialog bearing the app name.
  private static func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("Test failed: \(message)\n".utf8))
    exit(1)
  }

  private static func check(_ condition: Bool, line: Int = #line) {
    if !condition { fail("MacTests.swift line \(line)") }
  }

  @MainActor static func main() async {
    do { try await runTests() } catch { fail(error.localizedDescription) }
  }

  @MainActor static func runTests() async throws {
    if CommandLine.arguments.count == 2 {
      try await exerciseSession(URL(filePath: CommandLine.arguments[1]))
      return
    }
    rendererTests()
    let controller = GCController.withExtendedGamepad()
    let snapshot = controller.extendedGamepad!
    snapshot.buttonA.setValue(1)
    snapshot.leftTrigger.setValue(1)
    snapshot.dpad.setValueForXAxis(0, yAxis: 1)
    snapshot.leftThumbstick.xAxis.setValue(1)
    let regular = PadState(snapshot, swapAB: false)
    let swapped = PadState(snapshot, swapAB: true)
    check(regular.packed(deadzone: 10) == 0x0055_00a8)
    check(swapped.packed(deadzone: 10) == 0x0055_0068)

    var pad = PadState()
    pad.x = 0.07
    pad.y = 0.02
    check(pad.packed(deadzone: 10) == 0)
    pad.x = -1
    pad.y = 0
    pad.cY = 1
    pad.set(7, true)
    check(pad.packed(deadzone: 10) == 0x00ab_0880)
    pad.x = 1
    pad.y = -1
    pad.cX = -0.7
    check(pad.packed(deadzone: 10) == 0xba46_0a80)
    pad.x = 0
    pad.y = 1
    pad.cX = 0.4
    pad.cY = 0
    check(pad.packed(deadzone: 10) == 0x5500_0080)

    let ports = assignedPorts([nil, 2, 3, nil], available: [2, 3, 4], first: 0)
    check(ports == [4, 2, 3, nil])
    check(assignedPorts(ports, available: [3, 4], first: 1) == [nil, 4, 3, nil])
    check(assignedPorts(ports, available: [], first: 0) == [nil, nil, nil, nil])
    var settings = PlaySettings()
    settings.integerScaling = true
    let data = try JSONEncoder().encode(settings)
    let wire = try JSONSerialization.jsonObject(with: data) as? [String: Any]
    check(wire?["integer_scaling"] as? Bool == true && wire?["integerScaling"] == nil)
    check(wire?["renderer"] == nil)
    let decoded = try JSONDecoder().decode(PlaySettings.self, from: data)
    check(settings == decoded)

    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    let nested = root.appending(path: "Test Files")
    try FileManager.default.createDirectory(at: nested, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let file = nested.appending(path: "Test Game.Z64")
    try Data([0x80, 0x37, 0x12, 0x40]).write(to: file)
    try Data([0, 0, 0, 0]).write(to: root.appending(path: "Ignore.bin"))
    try Data().write(to: root.appending(path: "Ignore.txt"))
    let store = root.appending(path: "Library.json")
    let library = Library(store: store)
    library.add([root, file])
    while library.importing { try await Task.sleep(for: .milliseconds(10)) }
    check(library.games.count == 1)
    let game = library.games[0]
    check(game.name == "Test Game")
    library.section = .recent
    check(library.results.isEmpty)
    library.section = .favorites
    library.favorite(game)
    check(library.results.count == 1)
    let restored = Library(store: store)
    check(restored.games.first?.favorite == true)
    restored.query = "unmatched"
    check(restored.results.isEmpty)
    restored.remove(game)
    check(FileManager.default.fileExists(atPath: file.path))
    check(Library(store: store).games.isEmpty)
    print("Passed pad input, hot-plug, settings and library tests.")
  }

  static func rendererTests() {
    let legacy = ["CartelloPlayer", "test.z64", "{}"]
    check(Renderer.parse(legacy) == .kosmickrisp)
    #if CARTELLO_INTERNAL
      check(Renderer.parse(legacy + ["moltenvk"]) == .moltenvk)
      check(Renderer.moltenvk.driverID == 14)
    #else
      check(Renderer.allCases == [.kosmickrisp])
      check(Renderer.parse(legacy + ["moltenvk"]) == nil)
    #endif
    check(Renderer.primary.driverID == 28)
    check(Renderer.parse(legacy + ["kosmickrisp"]) == .kosmickrisp)
    check(Renderer.parse(legacy + ["external"]) == nil)
    let inherited = [
      "VK_ADD_DRIVER_FILES": "bad", "VK_DRIVER_FILES": "bad", "VK_ICD_FILENAMES": "bad",
      "VK_LOADER_DRIVERS_SELECT": "*", "MESA_KK_EXPERIMENTAL": "all",
      "SDL_VULKAN_LIBRARY": "bad", "GRANITE_VULKAN_DEVICE_INDEX": "5",
      "PARALLEL_RDP_ALLOW_EXTERNAL_HOST": "1", "HOME": "/test",
    ]
    for renderer in Renderer.allCases {
      let clean = renderer.environment(inherited)
      check(clean["HOME"] == "/test")
      check(clean["VK_DRIVER_FILES"] == nil && clean["VK_ICD_FILENAMES"] == nil)
      check(clean["SDL_VULKAN_LIBRARY"] == nil && clean["MESA_KK_EXPERIMENTAL"] == nil)
      check((clean["VK_LOADER_SEARCH_ONLY_IN_BUNDLE"] == "1") == (renderer == .kosmickrisp))
      // Only a diagnostic launch may force the copy path for comparisons.
      check(clean["PARALLEL_RDP_ALLOW_EXTERNAL_HOST"] == nil)
      let timers = ["PARALLEL_RDP_BENCH": "9", "CARTELLO_GPU_TIMERS": "2",
        "CARTELLO_DIAGNOSTICS": "1", "CARTELLO_TEST_DATA": "/test"]
      check(renderer.environment(["PARALLEL_RDP_BENCH": "2"])["PARALLEL_RDP_BENCH"] == nil)
      #if CARTELLO_PROFILE
        check(renderer.environment(timers)["PARALLEL_RDP_BENCH"] == (renderer == .kosmickrisp ? "2" : nil))
      #else
        check(renderer.environment(timers)["PARALLEL_RDP_BENCH"] == nil)
      #endif
      let forceCopy = ["PARALLEL_RDP_ALLOW_EXTERNAL_HOST": "0"]
      check(renderer.environment(forceCopy)["PARALLEL_RDP_ALLOW_EXTERNAL_HOST"] == nil)
      let diagnostic = renderer.environment([
        "CARTELLO_DIAGNOSTICS": "1", "PARALLEL_RDP_ALLOW_EXTERNAL_HOST": "0",
      ])
      check(diagnostic["PARALLEL_RDP_ALLOW_EXTERNAL_HOST"] == "0")
    }
    var test = LaunchProgress(requested: .kosmickrisp)
    test.receive("CARTELLO_V1 GPU 14 1.4 import warm shared timeline | Apple | MoltenVK")
    check(test.active == nil)
    test.receive("CARTELLO_V1 ERROR identity")
    check(test.failure == "identity" && !test.entered && !test.ready)
    var session = LaunchProgress(requested: .primary)
    session.receive("CARTELLO_V1 GPU 28 1.4 import warm shared timeline | Apple | KosmicKrisp")
    check(session.active == .kosmickrisp)
    print("Passed renderer defaults, driver identity and environment isolation tests.")
  }

  @MainActor static func exerciseSession(_ file: URL) async throws {
    _ = NSApplication.shared
    let store = file.deletingLastPathComponent().appending(path: "test.json")
    let library = Library(store: store)
    let env = ProcessInfo.processInfo.environment
    guard
      let renderer = Renderer(rawValue: env["CARTELLO_TEST_DRIVER"] ?? Renderer.primary.rawValue),
      let testRoot = env["CARTELLO_TEST_DATA"]
    else { fail("Missing test root or invalid driver") }
    check(library.progress.requested == .kosmickrisp)
    #if CARTELLO_INTERNAL
      check(library.nextRenderer == .kosmickrisp)
      library.nextRenderer = renderer
    #endif
    library.pads.start()
    defer { library.pads.stop() }
    let gameURL = file.resolvingSymlinksInPath().standardizedFileURL
    let previousPlay = library.games.first(where: { $0.url == gameURL })?.lastPlayed
    let start = ContinuousClock.now
    library.add([file], play: true)
    for _ in 0..<400 {
      if library.ready || library.error != nil { break }
      try await Task.sleep(for: .milliseconds(50))
    }
    #if CARTELLO_INTERNAL
      check(library.nextRenderer == .kosmickrisp)
    #endif
    if env["CARTELLO_TEST_BAD_DRIVER"] == "1" {
      check(library.error != nil && library.playing == nil)
      check(library.progress.failure == "driver" && library.progress.active == nil)
      check(!library.progress.entered && !library.ready)
      check(library.games.first(where: { $0.url == gameURL })?.lastPlayed == previousPlay)
      return
    }
    guard library.ready else {
      fail(library.error ?? "Timed out starting player")
    }
    check(library.progress.active == renderer && library.progress.entered)
    print(library.progress.details)
    print("Ready in \(start.duration(to: .now))")
    check(library.games.first(where: { $0.url == gameURL })?.lastPlayed != previousPlay)
    try await Task.sleep(for: .milliseconds(500))
    library.send(.save)
    let states = URL(filePath: testRoot).appending(path: "data/states")
    let manager = FileManager.default
    var saved = false
    for _ in 0..<100 {
      let files = try manager.contentsOfDirectory(atPath: states.path)
      if files.contains(where: { $0.hasSuffix(".state0") }) {
        saved = true
        break
      }
      try await Task.sleep(for: .milliseconds(50))
    }
    check(saved)
    try await Task.sleep(for: .milliseconds(300))
    library.send(.load)
    for _ in 0..<120 {
      if library.progress.loaded { break }
      try await Task.sleep(for: .milliseconds(50))
    }
    check(library.progress.loaded && library.progress.presented)
    library.send(.pause)
    try await Task.sleep(for: .milliseconds(150))
    library.stop()
    for _ in 0..<200 {
      if library.playing == nil { break }
      try await Task.sleep(for: .milliseconds(50))
    }
    check(library.playing == nil && library.error == nil)
    check(library.progress.drained && library.progress.exited)
    print("Library verified driver, present, load, pause and clean termination.")
  }
}
