import SwiftUI

struct ProfileMenu: View {
  @Bindable var library: Library
  let device: PadDevice
  let port: Int
  @State private var prompt: Prompt?
  @State private var name = ""

  private enum Prompt: String, Identifiable {
    case create = "New Profile"
    case rename = "Rename Profile"
    case delete = "Delete Profile"
    var id: Self { self }
  }

  private var bank: ProfileBank { library.settings[profiles: device] }
  private var selected: ProfileChoice { library.settings.selection(device, port: port) }
  private var current: ControllerProfile? { bank.profile(selected) }

  var body: some View {
    Menu {
      Picker(
        "Active profile",
        selection: Binding(
          get: { selected },
          set: { choice in
            library.settings[profiles: device].selections[device.slot] = choice
          })
      ) {
        Text("Automatic").tag(ProfileChoice.automatic)
        if library.settings.hasPlayerLayout(port) {
          Text("Player \(port + 1) Layout").tag(ProfileChoice.player)
        }
        ForEach(bank.profiles) { profile in
          Text(profile.name).tag(ProfileChoice.saved(profile.id))
        }
      }.pickerStyle(.inline)
      Divider()
      Button("New Profile…", systemImage: "plus") {
        name = ""
        prompt = .create
      }
      if let current {
        Button("Rename…", systemImage: "pencil") {
          name = current.name
          prompt = .rename
        }
        Button("Delete…", systemImage: "trash", role: .destructive) { prompt = .delete }
      }
    } label: {
      Label(
        current?.name ?? (selected == .player ? "Player \(port + 1) Layout" : "Automatic"),
        systemImage: "slider.horizontal.3"
      )
      .lineLimit(1)
    }
    .fixedSize(horizontal: false, vertical: true).frame(maxWidth: 300)
    .help(
      current?.name ?? "Changing an automatic layout creates a custom profile for this controller."
    )
    .alert(
      prompt?.rawValue ?? "Profile",
      isPresented: Binding(
        get: { prompt != nil }, set: { if !$0 { prompt = nil } }), presenting: prompt
    ) { action in
      if action == .delete {
        Button("Delete", role: .destructive) {
          if let current { library.settings[profiles: device].remove(current) }
        }
      } else {
        TextField("Profile name", text: $name)
        Button("Save") {
          let clean = name.trimmingCharacters(in: .whitespacesAndNewlines)
          if action == .rename, let current, let index = bank.profiles.firstIndex(of: current) {
            library.settings[profiles: device].profiles[index].name = clean
          } else {
            let layout = library.settings.layout(for: device, port: port)
            library.settings[profiles: device].add(clean, layout: layout, slot: device.slot)
          }
        }.disabled(!validName)
      }
      Button("Cancel", role: .cancel) {}
    } message: { action in
      switch action {
      case .create:
        Text(
          "Start with the current buttons and stick settings. Use a unique name up to 40 characters."
        )
      case .rename: Text("Use a unique name up to 40 characters.")
      case .delete:
        Text(
          "Delete “\(current?.name ?? "")”? Controllers using this profile will return to Automatic."
        )
      }
    }
  }

  private var validName: Bool {
    let clean = name.trimmingCharacters(in: .whitespacesAndNewlines)
    return !clean.isEmpty && clean.count <= 40 && bank.uniqueName(clean) == clean
  }
}
