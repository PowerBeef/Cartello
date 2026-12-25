import SwiftUI

struct Preferences: View {
  @Bindable var library: Library
  @AppStorage(CoverPreferences.downloads) private var automaticCovers = false

  #if CARTELLO_INTERNAL
    static let idealSize = CGSize(width: 530, height: 876)
  #else
    @Environment(SoftwareUpdates.self) private var updates
    static let idealSize = CGSize(width: 506, height: 896)
  #endif

  var body: some View {
    Form {
      #if CARTELLO_INTERNAL
        Section {
          AdaptiveField("Renderer for next game") {
            Picker("Renderer for next game", selection: $library.nextRenderer) {
              Text("KosmicKrisp (Default)").tag(Renderer.kosmickrisp)
              Text("MoltenVK (Reference)").tag(Renderer.moltenvk)
                .disabled(!Renderer.moltenvk.available)
            }
            .labelsHidden().disabled(library.playing != nil)
          }
        } header: {
          Text("Internal comparison")
        } footer: {
          Text("This choice applies to one launch. Later games use KosmicKrisp.")
        }
      #endif
      Section("Display") {
        Toggle("Start games in full screen", isOn: $library.settings.fullscreen)
          .help(
            "Press ⌥Return to switch modes during play. The pointer hides after three seconds of inactivity in full screen."
          )
        AdaptiveField("Internal resolution") {
          Picker("Internal resolution", selection: $library.settings.upscale) {
            ForEach([1, 2, 4, 8], id: \.self) { scale in
              Text(scale == 1 ? "Native" : "\(scale)×").tag(scale)
            }
          }.labelsHidden().pickerStyle(.segmented)
        }
        Toggle("Vertical sync", isOn: $library.settings.vsync)
        Toggle("Integer scaling", isOn: $library.settings.integerScaling)
        Toggle("Supersampling", isOn: $library.settings.ssaa).disabled(
          library.settings.upscale == 1)
        Toggle("CRT filter", isOn: $library.settings.crt)
        Toggle("Widescreen", isOn: $library.settings.widescreen)
      }
      Section {
        AdaptiveField("Volume") {
          HStack {
            Slider(value: $library.settings.volume, in: 0...1, step: 0.05)
              .frame(minWidth: 110, idealWidth: 165, maxWidth: 260).accessibilityLabel("Volume")
            Text(library.settings.volume, format: .percent.precision(.fractionLength(0)))
              .monospacedDigit().fixedSize()
          }
        }
        Toggle("Overclock the emulated CPU", isOn: $library.settings.overclock)
        Toggle("Enable rewind", isOn: $library.settings.rewind)
      } header: {
        Text("Gameplay")
      } footer: {
        Text("Changes apply the next time you launch a game. Overclocking may change game timing.")
      }
      Section {
        AdaptiveField("Item size") {
          LibrarySizePicker().labelsHidden()
        }
        Toggle("Download covers automatically", isOn: $automaticCovers)
      } header: {
        Text("Library")
      } footer: {
        Text(
          "When enabled, Cartello requests front covers from [n64-tools](https://github.com/n64-tools/n64-flashcart-menu-metadata) through GitHub using your game code and region. Game files and filenames stay on this Mac."
        )
        .fixedSize(horizontal: false, vertical: true)
      }
      #if !CARTELLO_INTERNAL
        if updates.enabled {
          Section {
            AdaptiveField("Cartello \(UpdatePolicy.displayVersion(updates.version))") {
              Button(
                updates.available == nil
                  ? "Check Now" : updates.trusted ? "Review Update…" : "View Release"
              ) {
                if updates.available == nil {
                  updates.check(in: library)
                } else {
                  updates.review(in: library)
                }
              }.disabled(!library.canUpdate || updates.checking)
            }
            Toggle("Automatically check for updates", isOn: Bindable(updates).automatic)
          } header: {
            Text("Software Update")
          } footer: {
            VStack(alignment: .leading, spacing: 3) {
              Text(
                library.canUpdate
                  ? updates.status : "Updates are available when the library is idle.")
              if !updates.trusted {
                Text("Local build. Install an official release to update in Cartello.")
              }
            }.fixedSize(horizontal: false, vertical: true)
          }
        }
      #endif
      Button("Restore Gameplay and Display Defaults") {
        library.settings.resetGameplayAndDisplay()
        #if CARTELLO_INTERNAL
          library.nextRenderer = .primary
        #endif
      }
    }
    .formStyle(.grouped)
    .frame(
      minWidth: 340, idealWidth: Self.idealSize.width, maxWidth: 720,
      minHeight: 260, idealHeight: Self.idealSize.height, maxHeight: 960)
  }
}
