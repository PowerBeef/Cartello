import GameController
import SwiftUI

struct ControllersView: View {
  @Bindable var library: Library
  @State private var port = 0
  @State private var page = Page.buttons
  @State private var editing: PadAction?
  @State private var highlight: PadAction?
  @State private var replace = false
  @State private var copySource: Int?
  @State private var help = false
  @Environment(\.scenePhase) private var phase

  private enum Page: String, CaseIterable {
    case buttons = "Buttons"
    case sticks = "Sticks"
    case options = "Options"
  }

  private enum SectionPart { case preview, settings }

  private var layout: Binding<PadLayout> {
    let target = device
    let index = port
    return Binding(
      get: { library.settings.layout(for: target, port: index) },
      set: { library.settings.save($0, for: target, port: index) })
  }

  private var device: PadDevice? { library.pads.devices[port] }
  private var pad: PadSource? { device?.source }

  private func playerLayout(_ source: Int) -> PadLayout {
    library.settings.layout(for: library.pads.devices[source], port: source)
  }

  private var controller: GCController? { library.pads.ports[port] }
  private var reserved: Bool { port == 0 && library.settings.keyboardOnly }

  var body: some View {
    GeometryReader { geo in
      let split = geo.size.width >= 680
      Group {
        if split {
          HStack(alignment: .top, spacing: 0) {
            VStack(spacing: 12) {
              playerPicker.padding(.horizontal, 16)
              ScrollView {
                overview(size: min(390, max(212, geo.size.height - 206)))
                  .frame(maxWidth: .infinity, minHeight: max(0, geo.size.height - 78))
                  .padding(.bottom, 14)
              }
            }
            .frame(width: min(geo.size.width * 0.44, 470))
            VStack(spacing: 12) {
              pagePicker.padding(.horizontal, 20)
              ScrollView {
                controls.padding(.horizontal, 20).padding(.bottom, 24)
              }
            }
          }
          .frame(maxWidth: 1090).padding(.top, 16).frame(maxWidth: .infinity)
        } else {
          let inset: CGFloat = geo.size.width < 400 ? 12 : 20
          VStack(spacing: 12) {
            ViewThatFits(in: .horizontal) {
              HStack(spacing: 16) {
                playerPicker
                pagePicker
              }
              VStack(spacing: 10) {
                playerPicker
                pagePicker
              }
            }
            .padding(.horizontal, inset)
            ScrollViewReader { scroll in
              ScrollView {
                VStack(spacing: 16) {
                  overview(size: min(270, max(210, geo.size.height * 0.34)))
                    .id(SectionPart.preview)
                  controls.id(SectionPart.settings)
                }
                .padding(.horizontal, inset).padding(.bottom, 20)
                .frame(maxWidth: .infinity)
              }
              .onChange(of: page) { scroll.scrollTo(SectionPart.settings, anchor: .top) }
              .onChange(of: port) { scroll.scrollTo(SectionPart.preview, anchor: .top) }
            }
          }
          .frame(maxWidth: 548).padding(.top, 12).frame(maxWidth: .infinity)
        }
      }
      .sheet(item: $editing) { action in
        BindingEditor(action: action, pad: pad, layout: layout)
          .frame(idealHeight: min(334, max(240, geo.size.height - 24)))
      }
      .toolbar { controllerToolbar(size: geo.size) }
    }
    .alert("Replace Player \(port + 1)’s layout?", isPresented: $replace) {
      Button(copySource == nil ? "Reset Layout" : "Copy Layout", role: .destructive) {
        if let copySource {
          layout.wrappedValue = playerLayout(copySource)
        } else if let device {
          library.settings[profiles: device].selections[device.slot] = .automatic
        } else {
          layout.wrappedValue = PadLayout()
        }
      }
      Button("Cancel", role: .cancel) {}
    } message: {
      if let copySource {
        Text(
          "This replaces the current buttons and stick settings with Player \(copySource + 1)’s layout."
        )
      } else if device != nil {
        Text(
          "Use the detected layout for this controller. Your saved profiles will stay available.")
      } else {
        Text("This restores the default gamepad buttons and stick settings for this player.")
      }
    }
    .onChange(of: controller) {
      editing = nil
      replace = false
      highlight = nil
    }
    .onChange(of: page) { highlight = nil }
    .onChange(of: port) { highlight = nil }
  }

  @ToolbarContentBuilder private func controllerToolbar(size: CGSize) -> some ToolbarContent {
    ToolbarItemGroup {
      Button("Controls Guide", systemImage: "keyboard") { help.toggle() }
        .help("Keyboard and gamepad shortcuts")
        .popover(isPresented: $help) {
          ScrollView { ControlsGuide() }
            .frame(
              width: min(348, max(280, size.width - 24)),
              height: min(504, max(190, size.height - 32)))
        }
      Menu("Layout Actions", systemImage: "ellipsis.circle") {
        Button("Swap A and B", systemImage: "arrow.left.arrow.right") {
          layout.wrappedValue.swapAB()
        }
        Menu("Copy Layout From", systemImage: "doc.on.doc") {
          ForEach(0..<4) { source in
            if source != port {
              Button("Player \(source + 1)…") {
                copySource = source
                replace = true
              }.disabled(layout.wrappedValue == playerLayout(source))
            }
          }
        }
        Divider()
        Button(
          device == nil ? "Reset Player \(port + 1)…" : "Use Automatic Layout…",
          systemImage: "arrow.counterclockwise"
        ) {
          copySource = nil
          replace = true
        }
        .disabled(
          device.map { library.settings.selection($0, port: port) == .automatic }
            ?? (layout.wrappedValue == PadLayout()))
      }.help("Swap, copy or reset this layout")
    }
  }

  private var playerPicker: some View {
    ViewThatFits(in: .horizontal) {
      Picker("Player layout", selection: $port) {
        ForEach(0..<4) { index in Text("Player \(index + 1)").tag(index) }
      }
      Picker("Player layout", selection: $port) {
        ForEach(0..<4) { index in
          Text("P\(index + 1)").accessibilityLabel("Player \(index + 1)").tag(index)
        }
      }
    }.labelsHidden().pickerStyle(.segmented).frame(maxWidth: 410)
  }

  private var pagePicker: some View {
    Picker("Controller settings", selection: $page) {
      ForEach(Page.allCases, id: \.self) { page in Text(page.rawValue).tag(page) }
    }.labelsHidden().pickerStyle(.segmented)
  }

  private func overview(size: CGFloat) -> some View {
    let mapper = pad.map { PadMapper(layout.wrappedValue, source: $0) }
    return VStack(spacing: 15) {
      TimelineView(.animation(minimumInterval: 1 / 30, paused: pad == nil || phase != .active)) {
        _ in
        let word = mapper?.read() ?? 0
        VStack(spacing: 12) {
          ControllerPreview(
            value: word, highlight: $highlight, edit: { editing = $0 },
            sticks: { page = .sticks }
          )
          .frame(maxWidth: size)
          if page == .sticks {
            HStack(spacing: 24) {
              ForEach(["X", "Y"], id: \.self) { axis in
                Text("\(axis)  \(Int8(truncatingIfNeeded: word >> (axis == "X" ? 16 : 24)))")
                  .monospacedDigit().fixedSize()
              }
            }.foregroundStyle(.secondary)
          }
        }
      }
      VStack(spacing: 6) {
        if let device {
          let peers = library.pads.devices.compactMap { $0 }.filter { $0.model == device.model }
          let suffix = peers.count > 1 || device.slot > 0 ? " · \(device.slot + 1)" : ""
          HStack(spacing: 6) {
            Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
              .accessibilityLabel("Connected")
            Text(device.source.name + suffix).font(.headline).lineLimit(2).help(
              device.source.name + suffix)
          }
          ProfileMenu(library: library, device: device, port: port).id(controller)
          if device.source.digitalOnly {
            Text(
              layout.wrappedValue.dpadAsStick == false ? "D-pad mode" : "D-pad controls the stick"
            )
            .font(.caption).foregroundStyle(.secondary)
          }
        } else {
          Text(reserved ? "Keyboard only" : "No gamepad connected").font(.headline)
          Text(
            reserved
              ? "Turn off keyboard reservation in Options to use a gamepad here."
              : "Click a button to edit its mapping. Connect via Bluetooth or USB to test it."
          )
          .foregroundStyle(.secondary).frame(maxWidth: 268)
        }
      }
      .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
      if library.playing != nil {
        Text("Changes apply to the next game.").font(.callout).foregroundStyle(.secondary)
      }
    }.padding(.horizontal, 12)
  }

  @ViewBuilder private var controls: some View {
    VStack(alignment: .leading, spacing: 20) {
      switch page {
      case .buttons:
        group("Action buttons", actions: [.a, .b, .start, .z, .l, .r])
        group("C buttons", actions: [.cUp, .cDown, .cLeft, .cRight])
        if pad?.digitalOnly == true && layout.wrappedValue.dpadAsStick != false {
          Text("The D-pad moves the analog stick. Change its role in Sticks to map directions.")
            .font(.callout).foregroundStyle(.secondary)
        } else {
          group("Directional pad", actions: [.dUp, .dDown, .dLeft, .dRight])
        }
        group("Shortcuts", actions: [.shortcuts])
        Button("View Controls Guide") { help = true }.buttonStyle(.link)
      case .sticks:
        sticks
      case .options:
        options
      }
    }.frame(maxWidth: .infinity, alignment: .leading)
  }

  private func group(_ title: String, actions: [PadAction]) -> some View {
    panel(title) {
      ForEach(actions) { action in
        if action != actions.first { Divider() }
        let inputs = layout.wrappedValue[action]
        let names = inputs.map { input in
          let name = input.name(pad, layout: layout.wrappedValue)
          if let pad, pad.press(input, layout: layout.wrappedValue) == nil {
            return name + " (unavailable)"
          }
          return name
        }
        let label = names.isEmpty ? "Unassigned" : names.joined(separator: " or ")
        Button {
          editing = action
        } label: {
          HStack(spacing: 10) {
            ActionBadge(action: action)
            ViewThatFits(in: .horizontal) {
              HStack(spacing: 6) {
                Text(action.title).fontWeight(.medium)
                Spacer(minLength: 4)
                assignments(inputs)
              }
              VStack(alignment: .leading, spacing: 4) {
                Text(action.title).fontWeight(.medium)
                assignments(inputs).fixedSize(horizontal: false, vertical: true)
              }
              .frame(maxWidth: .infinity, alignment: .leading)
            }
            Image(systemName: "chevron.right").font(.caption.bold()).foregroundStyle(.tertiary)
          }
          .padding(.horizontal, 12).padding(.vertical, 9)
          .background(highlight == action ? Color.accentColor.opacity(0.1) : .clear)
          .contentShape(.rect)
        }
        .buttonStyle(.plain).accessibilityLabel(action.title).accessibilityValue(label)
        .accessibilityHint("Change gamepad inputs")
        .onHover { over in
          if over { highlight = action } else if highlight == action { highlight = nil }
        }
      }
    }
  }

  private func assignments(_ inputs: [PadInput]) -> some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 5) { inputLabels(inputs) }
      VStack(alignment: .leading, spacing: 2) { inputLabels(inputs) }
    }
    .foregroundStyle(.secondary)
  }

  @ViewBuilder private func inputLabels(_ inputs: [PadInput]) -> some View {
    if inputs.isEmpty { Text("Unassigned") }
    ForEach(inputs, id: \.self) { input in
      if input != inputs.first { Text("or").font(.caption) }
      InputLabel(input: input, pad: pad, layout: layout.wrappedValue)
    }
  }

  private func panel<Content: View>(_ title: String, @ViewBuilder content: () -> Content)
    -> some View
  {
    VStack(alignment: .leading, spacing: 8) {
      Text(title).font(.headline).accessibilityAddTraits(.isHeader)
      VStack(spacing: 0, content: content)
        .background(.quaternary.opacity(0.45), in: .rect(cornerRadius: 12))
        .clipShape(.rect(cornerRadius: 12))
        .overlay { RoundedRectangle(cornerRadius: 12).strokeBorder(.quaternary) }
    }
  }

  @ViewBuilder private var sticks: some View {
    panel("Analog stick") {
      VStack(spacing: 14) {
        if pad?.digitalOnly == true {
          AdaptiveField("Use D-pad for") {
            Picker(
              "Use D-pad for",
              selection: Binding(
                get: { layout.wrappedValue.dpadAsStick != false },
                set: { layout.wrappedValue.dpadAsStick = $0 })
            ) {
              Text("Analog Stick").tag(true)
              Text("D-Pad").tag(false)
            }.labelsHidden().pickerStyle(.segmented)
          }
        } else if pad?.dualStick != false {
          AdaptiveField("Input") {
            Picker("Analog stick", selection: layout.rightStick) {
              Text("Left Stick").tag(false)
              Text("Right Stick").tag(true)
            }.labelsHidden().pickerStyle(.segmented)
          }
        }
        slider("Dead zone", layout.deadzone, 0...40)
        slider("Sensitivity", layout.sensitivity, 50...150)
        Divider()
        setting("Invert horizontal axis", isOn: layout.invertX)
        setting("Invert vertical axis", isOn: layout.invertY)
      }.padding(14)
    }
    if pad?.dualStick != false {
      panel(layout.wrappedValue.rightStick ? "Left stick" : "Right stick") {
        VStack(alignment: .leading, spacing: 8) {
          slider("Button threshold", layout.threshold, 15...90)
          Text("Move this stick past the threshold to press its assigned buttons.")
            .font(.callout).foregroundStyle(.secondary)
        }.padding(14)
      }
    }

  }

  private func setting(_ title: String, isOn: Binding<Bool>) -> some View {
    HStack {
      Text(title)
      Spacer()
      Toggle(title, isOn: isOn).labelsHidden().toggleStyle(.switch)
    }
  }

  private func slider(_ title: String, _ value: Binding<Double>, _ range: ClosedRange<Double>)
    -> some View
  {
    VStack(spacing: 4) {
      HStack {
        Text(title)
        Spacer()
        Text("\(Int(value.wrappedValue))%").monospacedDigit().foregroundStyle(.secondary)
      }
      Slider(
        value: Binding(get: { value.wrappedValue }, set: { value.wrappedValue = $0.rounded() }),
        in: range
      ).accessibilityLabel(title)
        .accessibilityValue("\(Int(value.wrappedValue)) percent")
    }
  }

  @ViewBuilder private var options: some View {
    if let device, controller?.haptics != nil {
      panel("This profile") {
        setting(
          "Allow rumble",
          isOn: Binding(
            get: { layout.wrappedValue.rumbleEnabled != false },
            set: { layout.wrappedValue.rumbleEnabled = $0 })
        )
        .disabled(!library.settings.rumble).padding(14)
      }.help(device.source.name)
    }
    panel("All players") {
      VStack(alignment: .leading, spacing: 14) {
        setting("Rumble on supported gamepads", isOn: $library.settings.rumble)
        Divider()
        AdaptiveField("Minimum players") {
          Picker("Minimum players", selection: $library.settings.players) {
            ForEach(1...4, id: \.self) { Text(String($0)).tag($0) }
          }.labelsHidden().pickerStyle(.segmented)
        }
        Text("Set this before launching a game to leave ports open for players joining later.")
          .font(.callout).foregroundStyle(.secondary)
        Divider()
        setting("Reserve Player 1 for keyboard", isOn: $library.settings.keyboardOnly)
        Text(
          "By default, the first gamepad shares Player 1 with the keyboard. Reserving it moves gamepads to Players 2–4."
        )
        .font(.callout).foregroundStyle(.secondary)
      }.padding(14)
    }
    Button("Controls Guide", systemImage: "keyboard") { help = true }
  }
}

private struct ControlsGuide: View {
  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Label("Keyboard", systemImage: "keyboard").font(.headline)
      Grid(alignment: .leading, horizontalSpacing: 20, verticalSpacing: 7) {
        ForEach(
          [
            ["Analog stick", "Arrow keys"], ["D-Pad", "W A S D"], ["C buttons", "I J K L"],
            ["A / B", "Left Shift / Left Control"], ["L / R", "X / C"], ["Z", "Z"],
            ["Start", "Return"], ["Change Pak", "Comma"], ["Save slot", "Option + 0–9"],
            ["Pause menu", "Escape"], ["Rewind", "F6 when enabled"],
          ], id: \.first
        ) { row in
          GridRow {
            Text(row[0])
            Text(row[1]).foregroundStyle(.secondary)
          }
        }
      }
      Divider()
      Label("Gamepad shortcuts", systemImage: "gamecontroller").font(.headline)
      Text("Tap the shortcut button to pause. Hold it and press an N64 button for these shortcuts.")
        .foregroundStyle(.secondary)
      Grid(alignment: .leading, horizontalSpacing: 20, verticalSpacing: 7) {
        ForEach(
          [
            ["Save / Load", "L / R"], ["Change Pak", "B"], ["Fast forward", "Z"],
            ["Rewind", "C Left"], ["Stop game", "Start"],
          ], id: \.first
        ) { row in
          GridRow {
            Text(row[0])
            Text(row[1]).foregroundStyle(.secondary)
          }
        }
      }
    }.frame(maxWidth: .infinity, alignment: .leading).padding(18)
  }
}
