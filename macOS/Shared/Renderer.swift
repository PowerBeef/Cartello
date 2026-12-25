import Foundation

enum Renderer: String, CaseIterable, Sendable {
  case kosmickrisp
  #if CARTELLO_INTERNAL
    case moltenvk
  #endif

  static let primary = Renderer.kosmickrisp

  var name: String {
    switch self {
    case .kosmickrisp: "KosmicKrisp"
    #if CARTELLO_INTERNAL
      case .moltenvk: "MoltenVK"
    #endif
    }
  }

  var driverID: UInt32 {
    switch self {
    case .kosmickrisp: 28
    #if CARTELLO_INTERNAL
      case .moltenvk: 14
    #endif
    }
  }

  static func parse(_ arguments: [String]) -> Self? {
    switch arguments.count {
    case 3: .primary
    case 4: Self(rawValue: arguments[3])
    default: nil
    }
  }

  var available: Bool {
    guard let executable = Bundle.main.executableURL else { return false }
    return available(in: executable.deletingLastPathComponent().deletingLastPathComponent())
  }

  func available(in contents: URL) -> Bool {
    let root = contents.resolvingSymlinksInPath().standardizedFileURL
    let manager = FileManager.default
    func local(_ name: String) -> Bool {
      let file = root.appending(path: name)
      return manager.isReadableFile(atPath: file.path)
        && file.resolvingSymlinksInPath().standardizedFileURL.path == file.path
    }
    #if CARTELLO_INTERNAL
      if self == .moltenvk { return local("Frameworks/libMoltenVK.dylib") }
    #endif
    let directory = root.appending(path: "Resources/vulkan/icd.d")
    let manifest = "cartello_kk.json"
    guard local("Frameworks/libvulkan.1.dylib"),
      local("Frameworks/libvulkan_kosmickrisp.dylib"),
      local("Frameworks/libSPIRV-Tools.dylib"),
      local("Resources/vulkan/icd.d/" + manifest),
      let files = try? manager.contentsOfDirectory(atPath: directory.path),
      files.filter({ $0.lowercased().hasSuffix(".json") }) == [manifest],
      let data = try? Data(contentsOf: directory.appending(path: manifest)),
      let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
      json["file_format_version"] as? String == "1.0.1",
      let icd = json["ICD"] as? [String: Any],
      icd["api_version"] as? String == "1.4.363",
      icd["library_path"] as? String == "../../../Frameworks/libvulkan_kosmickrisp.dylib"
    else { return false }
    return true
  }

  // The library and other players never inherit a session's overrides.
  func environment(_ inherited: [String: String]) -> [String: String] {
    let diagnostics = inherited["CARTELLO_DIAGNOSTICS"] == "1"
    var result = inherited.filter { key, _ in
      if diagnostics
        && [
          "VK_LAYER_PATH", "VK_KHRONOS_VALIDATION_VALIDATE_SYNC", "VK_LOADER_LAYERS_ENABLE",
          "VK_LOADER_DEBUG",
          "MESA_KK_GPU_CAPTURE", "MESA_KK_GPU_CAPTURE_IMMEDIATELY", "MESA_KK_GPU_CAPTURE_DIRECTORY",
          "MESA_KK_DEBUG", "PARALLEL_RDP_SUBGROUP", "PARALLEL_RDP_SMALL_TYPES",
          "PARALLEL_RDP_ALLOW_EXTERNAL_HOST",
        ].contains(key)
      {
        return true
      }
      return !["VK_", "GRANITE_VULKAN_", "MESA_", "DYLD_", "PARALLEL_RDP_"].contains(
        where: key.hasPrefix)
        && key != "SDL_VULKAN_LIBRARY" && key != GameResource.lengthKey
    }
    #if CARTELLO_PROFILE
      // Rust checks the marker and temp-root boundary before initializing Vulkan.
      if diagnostics, self == .kosmickrisp, inherited["CARTELLO_TEST_DATA"] != nil,
        let level = inherited["CARTELLO_GPU_TIMERS"], ["1", "2"].contains(level)
      {
        result["PARALLEL_RDP_BENCH"] = level
      }
    #endif
    result["PARALLEL_RDP_SINGLE_THREADED_COMMAND"] = "1"
    if self == .kosmickrisp {
      result["VK_LOADER_SEARCH_ONLY_IN_BUNDLE"] = "1"
      result["VK_LOADER_LAYERS_DISABLE"] = "~implicit~"
    }
    return result
  }
}

// One instance per Process. A new player gets a new pipe and fresh evidence.
struct LaunchProgress {
  let requested: Renderer
  var active: Renderer?
  var details = ""
  var entered = false
  var ready = false
  var presented = false
  var failure: String?
  var pendingSaves = false
  var saveFailure = false
  var loaded = false
  var drained = false
  var exited = false

  // AUDIO_EMPTY and AUDIO_QUEUE are test-only diagnostics and never change launch state.
  mutating func receive(_ line: String) {
    guard line.utf8.count <= 1024 else { return }
    if line == "CARTELLO_READY" {
      ready = true
    } else if line.hasPrefix("CARTELLO_V1 GPU ") {
      let parts = line.components(separatedBy: " | ")
      let fields = parts[0].split(separator: " ")
      guard parts.count == 3, fields.count == 8,
        UInt32(fields[2]) == requested.driverID
      else { return }
      active = requested
      details = [
        "\(requested.name) · \(parts[2])", "\(parts[1]) · Vulkan \(fields[3])",
        "Memory \(fields[4]) · Pipeline cache \(fields[5])", "\(fields[6]) · \(fields[7])",
      ].joined(separator: "\n")
    } else if line == "CARTELLO_V1 RUNNING" {
      entered = true
    } else if line == "CARTELLO_V1 PRESENT" {
      presented = true
    } else if line == "CARTELLO_V1 SAVE pending" {
      pendingSaves = true
    } else if line == "CARTELLO_V1 SAVE recovered" {
      pendingSaves = false
    } else if line == "CARTELLO_V1 SAVE failed" {
      saveFailure = true
    } else if line == "CARTELLO_V1 LOAD ok" {
      loaded = true
    } else if line.hasPrefix("CARTELLO_V1 ERROR ") {
      let stage = String(line.dropFirst("CARTELLO_V1 ERROR ".count))
      if !stage.isEmpty && stage.allSatisfy({ $0.isLetter || $0 == "-" }) {
        failure = stage
      }
    }
  }
}
