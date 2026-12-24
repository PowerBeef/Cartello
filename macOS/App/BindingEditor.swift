import GameController
import SwiftUI

extension PadAction {
  var title: String {
    switch self {
    case .a: "A Button"
    case .b: "B Button"
    case .start: "Start"
    case .z: "Z Trigger"
    case .l: "L Shoulder"
    case .r: "R Shoulder"
    case .cUp: "C Up"
    case .cDown: "C Down"
    case .cLeft: "C Left"
    case .cRight: "C Right"
    case .dUp: "D-Pad Up"
    case .dDown: "D-Pad Down"
    case .dLeft: "D-Pad Left"
    case .dRight: "D-Pad Right"
    case .shortcuts: "Shortcut Button"
    }
  }

  var tint: Color {
    switch self {
    case .a: Color(red: 0.13, green: 0.42, blue: 0.94)
    case .b: Color(red: 0.02, green: 0.59, blue: 0.36)
    case .start: Color(red: 0.91, green: 0.22, blue: 0.25)
    case .cUp, .cDown, .cLeft, .cRight: Color(red: 1, green: 0.78, blue: 0.13)
    default: Color(red: 0.33, green: 0.36, blue: 0.44)
    }
  }

  var direction: String? {
    switch self {
    case .cUp, .dUp: "up"
    case .cDown, .dDown: "down"
    case .cLeft, .dLeft: "left"
    case .cRight, .dRight: "right"
    default: nil
    }
  }

  var isC: Bool { (8...11).contains(rawValue) }
}

struct ActionBadge: View {
  let action: PadAction
  var size: CGFloat = 23

  var body: some View {
    ZStack {
      Circle().fill(action.tint.gradient)
      if let direction = action.direction {
        Image(systemName: "arrowtriangle.\(direction).fill")
          .foregroundStyle(action.isC ? Color.black.opacity(0.7) : .white)
          .font(.system(size: size * 0.43))
      } else if action == .shortcuts {
        Image(systemName: "command")
      } else {
        Text(action == .start ? "S" : String(action.title.prefix(1)))
      }
    }
    .font(.system(size: size * 0.55, weight: .bold, design: .rounded))
    .foregroundStyle(.white).frame(width: size, height: size).accessibilityHidden(true)
  }
}

struct BindingEditor: View {
  let action: PadAction
  let pad: PadSource?
  @Binding var layout: PadLayout
  @Environment(\.dismiss) private var dismiss
  @Environment(\.scenePhase) private var phase
  @State private var choices: [PadInput?] = [nil, nil]
  @State private var listening: Int?

  private var proposal: PadLayout { layout.assigning(choices, to: action) }
  private var changes: [PadAction] {
    let next = proposal
    return PadAction.allCases.filter { $0 != action && next[$0] != layout[$0] }
  }

  var body: some View {
    VStack(spacing: 0) {
      ScrollView {
        VStack(spacing: 14) {
          ActionBadge(action: action, size: 48)
          Text(action.title).font(.title2.bold())
          VStack(spacing: 12) {
            assignment("Primary", slot: 0)
            assignment("Alternate", slot: 1)
          }
          VStack(spacing: 6) {
            if let listening {
              Label(
                pad?.dualStick == true
                  ? "Press a button or move the \(layout.rightStick ? "left" : "right") stick"
                  : "Press a gamepad button",
                systemImage: "gamecontroller.fill"
              ).foregroundStyle(.tint)
                .accessibilityValue(listening == 0 ? "Primary" : "Alternate")
            }
            if !changes.isEmpty {
              Text("Saving also changes").fontWeight(.medium)
              ForEach(changes) { other in
                let names = proposal[other].map { $0.name(pad, layout: layout) }
                Text(
                  "\(other.title) → \(names.isEmpty ? "Unassigned" : names.joined(separator: " or "))"
                )
              }
            } else if action == .shortcuts {
              Text("Tap to open the pause menu. Hold with another control for shortcuts.")
            } else if listening == nil {
              Text("Either input activates this N64 button.")
            }
          }
          .foregroundStyle(.secondary).multilineTextAlignment(.center)
          .fixedSize(horizontal: false, vertical: true)
        }.padding(20).frame(maxWidth: .infinity)
      }
      Divider()
      HStack {
        Button("Clear Both") {
          listening = nil
          choices = [nil, nil]
        }
        .disabled(choices.allSatisfy { $0 == nil })
        Spacer()
        Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
        Button("Save") {
          layout = proposal
          dismiss()
        }
        .keyboardShortcut(.defaultAction).disabled(proposal == layout)
      }.padding(16)
    }
    .frame(minWidth: 320, idealWidth: 426, maxWidth: 560, minHeight: 224, maxHeight: 540)
    .onAppear {
      let pair = layout[action]
      choices = [pair.first, pair.dropFirst().first]
      if pad != nil { listening = 0 }
    }
    .task(id: phase == .active ? listening : nil) {
      guard phase == .active, let slot = listening, let pad else { return }
      var recorder = PadRecorder()
      let checks = pad.available.compactMap { key in
        pad.press(key, layout: layout).map { (key, $0) }
      }
      while !Task.isCancelled {
        let down = Set(checks.compactMap { key, pressed in pressed() ? key : nil })
        if let input = recorder.sample(down), input != choices[1 - slot] {
          choices[slot] = input
          listening = nil
          return
        }
        do { try await Task.sleep(for: .milliseconds(16)) } catch { return }
      }
    }
  }

  private var inputs: [PadInput] {
    guard let pad else { return PadInput.allCases }
    return PadInput.allCases.filter { pad.press($0, layout: layout) != nil || choices.contains($0) }
  }

  private func assignment(_ title: String, slot: Int) -> some View {
    AdaptiveField(title) {
      HStack {
        Picker(
          title,
          selection: Binding(
            get: { choices[slot] },
            set: { input in
              listening = nil
              choices[slot] = input
            })
        ) {
          Text("Unassigned").tag(PadInput?.none)
          ForEach(inputs, id: \.self) { input in
            if [.leftShoulder, .dUp, .stickUp].contains(input) { Divider() }
            InputLabel(input: input, pad: pad, layout: layout).tag(Optional(input))
              .disabled(input == choices[1 - slot])
          }
        }.labelsHidden().frame(maxWidth: .infinity)
        if pad != nil {
          let active = listening == slot
          Button {
            listening = active ? nil : slot
          } label: {
            Image(systemName: active ? "stop.circle.fill" : "gamecontroller")
              .foregroundStyle(active ? Color.accentColor : .primary)
          }
          .help(active ? "Stop listening" : "Press a gamepad button for \(title)")
          .accessibilityLabel(active ? "Stop listening" : "Record \(title) input")
        }
      }
    }
  }
}
