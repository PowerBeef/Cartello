import GameController
import SwiftUI

struct Preferences: View {
  @Bindable var library: Library

  var body: some View {
    Form {
      #if CARTELLO_INTERNAL
        Section {
          Picker("Renderer for next game", selection: $library.nextRenderer) {
            Text("KosmicKrisp (Default)").tag(Renderer.kosmickrisp)
            Text("MoltenVK (Reference)").tag(Renderer.moltenvk)
              .disabled(!Renderer.moltenvk.available)
          }
          .disabled(library.playing != nil)
        } header: {
          Text("Internal comparison")
        } footer: {
          Text("This choice applies to one launch. Later games use KosmicKrisp.")
        }
      #endif
      Section("Display") {
        Picker("Internal resolution", selection: $library.settings.upscale) {
          ForEach([1, 2, 4, 8], id: \.self) { scale in
            Text(scale == 1 ? "Native" : "\(scale)×").tag(scale)
          }
        }.pickerStyle(.segmented)
        Toggle("Vertical sync", isOn: $library.settings.vsync)
        Toggle("Integer scaling", isOn: $library.settings.integerScaling)
        Toggle("Supersampling", isOn: $library.settings.ssaa).disabled(
          library.settings.upscale == 1)
        Toggle("CRT filter", isOn: $library.settings.crt)
        Toggle("Widescreen", isOn: $library.settings.widescreen)
        Toggle("Start in full screen", isOn: $library.settings.fullscreen)
      }
      Section {
        LabeledContent("Volume") {
          Slider(value: $library.settings.volume, in: 0...1, step: 0.05)
            .frame(width: 165).accessibilityLabel("Volume")
          Text(library.settings.volume, format: .percent.precision(.fractionLength(0)))
            .monospacedDigit().frame(width: 43, alignment: .trailing)
        }
        Toggle("Overclock the emulated CPU", isOn: $library.settings.overclock)
        Toggle("Enable rewind", isOn: $library.settings.rewind)
      } header: {
        Text("Gameplay")
      } footer: {
        Text("Changes apply the next time you launch a game. Overclocking may change game timing.")
      }
      Button("Restore Defaults") {
        library.settings = PlaySettings()
        #if CARTELLO_INTERNAL
          library.nextRenderer = .primary
        #endif
      }
    }
    .formStyle(.grouped)
    #if CARTELLO_INTERNAL
      .frame(width: 520, height: 654)
    #else
      .frame(width: 475, height: 548)
    #endif
  }
}

struct ControllersView: View {
  @Bindable var library: Library
  @State private var selected = 0

  var body: some View {
    Form {
      Section {
        Picker("Inspect port", selection: $selected) {
          ForEach(0..<4) { i in Text("Player \(i + 1)").tag(i) }
        }.pickerStyle(.segmented).labelsHidden()
        if let controller = library.pads.ports[selected], let pad = controller.extendedGamepad {
          LabeledContent(controller.vendorName ?? controller.productCategory) {
            Label("Connected", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
          }
          TimelineView(.periodic(from: .now, by: 1 / 30)) { _ in
            let state = PadState(pad, swapAB: library.settings.swapAB)
            let value = state.packed(deadzone: library.settings.deadzone)
            HStack {
              Stick(
                x: Float(Int8(truncatingIfNeeded: value >> 16)) / 85,
                y: Float(Int8(truncatingIfNeeded: value >> 24)) / 85)
              Spacer()
              VStack(spacing: 6) {
                ForEach(0..<2) { row in
                  HStack(spacing: 5) {
                    ForEach(0..<7) { col in
                      let bit = row * 7 + col
                      let down = value & (1 << bit) != 0
                      Text(
                        [
                          "→", "←", "↓", "↑", "Start", "Z", "B", "A", "C→", "C←", "C↓", "C↑", "R",
                          "L",
                        ][bit]
                      )
                      .font(.caption.bold()).frame(width: 36, height: 24)
                      .background(
                        down ? Color.accentColor : Color.secondary.opacity(0.1), in: .capsule
                      )
                      .foregroundStyle(down ? Color.white : .primary)
                    }
                  }
                }
              }
            }
          }
        } else {
          Label(
            selected == 0 ? "Keyboard ready" : "No controller connected",
            systemImage: selected == 0 ? "keyboard" : "gamecontroller")
        }
      } header: {
        Text("Player input")
      } footer: {
        Text(
          "Connect a gamepad over USB or Bluetooth. Players keep their ports during a game. Set the player count before launch to leave room for new connections."
        )
      }
      Section("Gamepad settings") {
        Picker("Minimum players", selection: $library.settings.players) {
          ForEach(1...4, id: \.self) { Text(String($0)).tag($0) }
        }
        Toggle("Reserve player one for the keyboard", isOn: $library.settings.keyboardOnly)
        Toggle("Swap A and B", isOn: $library.settings.swapAB)
        Toggle("Rumble on supported gamepads", isOn: $library.settings.rumble)
        LabeledContent("Stick dead zone") {
          Slider(value: $library.settings.deadzone, in: 0...40, step: 1)
            .frame(width: 165).accessibilityLabel("Stick dead zone")
          Text("\(Int(library.settings.deadzone))%").monospacedDigit().frame(width: 40)
        }
      }
      Section("Default controls") {
        Grid(alignment: .leading, horizontalSpacing: 36, verticalSpacing: 11) {
          GridRow {
            Text("N64")
            Text("Gamepad")
            Text("Keyboard")
          }.foregroundStyle(.secondary)
          ForEach(bindings, id: \.first) { row in
            GridRow {
              Text(row[0]).bold()
              Text(row[1])
              Text(row[2])
            }
          }
        }.padding(.vertical, 6)
      }
      Section("During a game") {
        Text(
          "Use the Game menu for pause, save, load and fast forward. Option + 0–9 changes the save slot. Press F6 to rewind when enabled."
        )
        Text(
          "Hold the gamepad’s Options button and press B to switch between the Controller Pak and Rumble Pak. On the keyboard, press comma."
        )
      }
    }.formStyle(.grouped)
  }
  private var bindings: [[String]] {
    [
      ["Stick", "Left stick", "Arrow keys"], ["D-pad", "D-pad", "W A S D"],
      ["A", library.settings.swapAB ? "Left face button" : "Bottom face button", "Left Shift"],
      ["B", library.settings.swapAB ? "Bottom face button" : "Left face button", "Left Control"],
      ["C buttons", "Right stick", "I J K L"], ["Z", "Either trigger", "Z"],
      ["L / R", "Shoulder buttons", "X / C"], ["Start", "Menu", "Return"],
    ]
  }
}

private struct Stick: View {
  let x: Float
  let y: Float
  var body: some View {
    Circle().fill(.secondary.opacity(0.1))
      .overlay {
        Circle().fill(.tint).frame(width: 16, height: 16)
          .offset(x: CGFloat(x) * 25, y: -CGFloat(y) * 25)
      }.frame(width: 70, height: 70)
  }
}
