import Foundation

enum ProfileChoice: Codable, Hashable {
  case automatic
  case player
  case saved(UUID)
}

struct ControllerProfile: Codable, Identifiable, Equatable {
  let id: UUID
  var name: String
  var layout: PadLayout
}

struct ProfileBank: Codable, Equatable {
  var profiles: [ControllerProfile] = []
  var selections: [Int: ProfileChoice] = [:]

  func profile(_ choice: ProfileChoice) -> ControllerProfile? {
    guard case .saved(let id) = choice else { return nil }
    return profiles.first { $0.id == id }
  }

  func uniqueName(_ base: String) -> String {
    var name = base
    var index = 1
    while profiles.contains(where: { $0.name.localizedCaseInsensitiveCompare(name) == .orderedSame }
    ) {
      index += 1
      name = "\(base) \(index)"
    }
    return name
  }

  mutating func add(_ name: String, layout: PadLayout, slot: Int) {
    let name = String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(40))
    let item = ControllerProfile(
      id: UUID(), name: uniqueName(name.isEmpty ? "Custom" : name), layout: layout)
    profiles.append(item)
    selections[slot] = .saved(item.id)
  }

  mutating func remove(_ profile: ControllerProfile) {
    profiles.removeAll { $0.id == profile.id }
    for (slot, choice) in selections where choice == .saved(profile.id) {
      selections[slot] = .automatic
    }
  }
}

// Slot is the occurrence of this model among connected controllers, independent
// of the N64 player port. Never treat a vendor name as a hardware serial number.
struct PadDevice {
  let source: PadSource
  let model: String
  let slot: Int

  init(_ source: PadSource, slot: Int) {
    self.source = source
    model = source.model
    self.slot = slot
  }
}

extension PlaySettings {
  subscript(profiles device: PadDevice) -> ProfileBank {
    get { controllerProfiles?[device.model] ?? ProfileBank() }
    set {
      if controllerProfiles == nil { controllerProfiles = [:] }
      controllerProfiles?[device.model] = newValue
    }
  }

  func selection(_ device: PadDevice, port: Int) -> ProfileChoice {
    let bank = self[profiles: device]
    if let choice = bank.selections[device.slot] { return choice }
    // Preserve explicit port edits from before auto-detection. Classic pads
    // need their own layout because they were previously invisible to Cartello.
    if device.source.dualStick && hasPlayerLayout(port) { return .player }
    return .automatic
  }

  func layout(for device: PadDevice?, port: Int) -> PadLayout {
    guard let device else { return self[player: port] }
    let choice = selection(device, port: port)
    if choice == .player { return self[player: port] }
    if let profile = self[profiles: device].profile(choice) { return profile.layout }
    var automatic = PadLayout.automatic(for: device.source)
    automatic.deadzone = deadzone
    if swapAB && device.source.family != .n64 { automatic.swapAB() }
    return automatic
  }

  mutating func save(_ layout: PadLayout, for device: PadDevice?, port: Int) {
    guard let device else {
      self[player: port] = layout
      return
    }
    var bank = self[profiles: device]
    if case .saved(let id) = selection(device, port: port),
      let index = bank.profiles.firstIndex(where: { $0.id == id })
    {
      bank.profiles[index].layout = layout
    } else {
      bank.add("Custom", layout: layout, slot: device.slot)
    }
    self[profiles: device] = bank
  }

  // The helper may see newly connected devices. Send active mappings for
  // each known model, without inactive layouts or user-provided profile names.
  func forPlayer(discoveryOrder: [PadDevice] = []) -> Self {
    var result = self
    result.controllerProfiles = controllerProfiles?.mapValues { bank in
      var active = bank
      active.profiles = bank.profiles.filter { bank.selections.values.contains(.saved($0.id)) }
      for index in active.profiles.indices { active.profiles[index].name = "" }
      return active
    }
    // A fresh helper numbers duplicates in discovery order. If slot zero
    // was unplugged, retain the surviving pad's selection for this launch.
    for (model, pads) in Dictionary(grouping: discoveryOrder, by: \.model) {
      guard var bank = result.controllerProfiles?[model] else { continue }
      let live = pads.map(\.slot)
      let ordered = live + (0..<4).filter { !live.contains($0) }
      let saved = bank.selections
      for (new, old) in ordered.enumerated() { bank.selections[new] = saved[old] }
      result.controllerProfiles?[model] = bank
    }
    return result
  }
}
