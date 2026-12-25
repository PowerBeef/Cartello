import SwiftUI

struct PauseView: View {
  let menu: PauseMenu

  var body: some View {
    GeometryReader { area in
      let layout = PauseLayout(viewport: area.size)
      ZStack {
        Color.black.opacity(0.46).ignoresSafeArea()
        if layout.width > 0 && layout.maxHeight > 0 {
          PauseCard(menu: menu, layout: layout)
            .frame(width: layout.width)
            .frame(maxHeight: layout.maxHeight)
        }
      }
      .frame(width: area.size.width, height: area.size.height)
    }
    .environment(\.colorScheme, .dark)
  }
}

private struct PauseCard: View {
  typealias Item = PauseMenu.Item
  let menu: PauseMenu
  let layout: PauseLayout

  private let mint = Color(red: 0.39, green: 0.96, blue: 0.86)
  private let danger = Color(red: 1, green: 0.49, blue: 0.45)
  private let ink = Color(red: 0.025, green: 0.11, blue: 0.13)
  @Environment(\.accessibilityReduceTransparency) private var solid
  @ScaledMetric(relativeTo: .body) private var bodySize: CGFloat = 14

  private var textScale: CGFloat { layout.textScale * bodySize / 14 }
  private var card: RoundedRectangle { .init(cornerRadius: layout.radius) }

  var body: some View {
    // Use the intrinsic height of the current page, including wrapped
    // labels, translated dates and status messages. Only overflow scrolls.
    ViewThatFits(in: .vertical) {
      content().fixedSize(horizontal: false, vertical: true)
      scrollingContent
    }
    .foregroundStyle(.white)
    .font(.system(size: 14 * textScale, weight: .medium))
    .background {
      card.fill(
        LinearGradient(
          colors: [
            Color(red: 0.10, green: 0.16, blue: 0.19),
            Color(red: 0.065, green: 0.075, blue: 0.10),
          ],
          startPoint: .topLeading, endPoint: .bottomTrailing
        )
      ).opacity(solid ? 1 : 0.97)
    }
    .clipShape(card)
    .overlay { card.strokeBorder(.white.opacity(0.16)) }
    .shadow(color: .black.opacity(0.38), radius: 26, y: 10)
  }

  private var scrollingContent: some View {
    // Keep results visible even when the action is far from the footer.
    let pinMessage = menu.message != nil && !layout.sidebar && layout.maxHeight >= 160
    return VStack(spacing: 0) {
      ScrollViewReader { proxy in
        ScrollView {
          content(pinningMessage: pinMessage)
        }
        .scrollIndicators(.never)
        .scrollBounceBehavior(.basedOnSize)
        .onChange(of: menu.focus, initial: true) { _, item in
          proxy.scrollTo(item, anchor: .center)
        }
        .onChange(of: layout) { _, _ in proxy.scrollTo(menu.focus, anchor: .center) }
      }
      if pinMessage {
        footer.padding(layout.inset)
      }
    }
  }

  private func content(pinningMessage: Bool = false) -> some View {
    Group {
      if layout.sidebar {
        HStack(spacing: 14) {
          VStack(alignment: .leading, spacing: 18) {
            header
            footer
          }.frame(width: layout.width * 0.30, alignment: .leading)
          Divider()
          pages
        }
      } else {
        VStack(alignment: .leading, spacing: layout.gap) {
          header
          pages
          if !pinningMessage { footer }
        }
      }
    }
    .padding(layout.inset)
    .frame(maxWidth: .infinity)
  }

  private var pages: some View {
    VStack(alignment: .leading, spacing: layout.gap) {
      switch menu.page {
      case .main: mainPage
      case .settings: settingsPage
      case .cheats, .variants: cheatsPage
      case .confirm(let action): confirmation(action)
      }
    }
  }

  private var isCheatPage: Bool {
    switch menu.page {
    case .cheats, .variants: true
    default: false
    }
  }

  private var header: some View {
    let arrangement =
      layout.sidebar
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
      : AnyLayout(HStackLayout(spacing: 12 * layout.scale))
    return arrangement {
      if layout.width >= 250 {
        Image(
          systemName: isCheatPage
            ? "wand.and.stars" : menu.page == .settings ? "slider.horizontal.3" : "pause.fill"
        )
        .font(.system(size: 17 * textScale, weight: .bold))
        .foregroundStyle(mint)
        .frame(width: layout.rowHeight, height: layout.rowHeight)
        .background(mint.opacity(0.12), in: .circle)
      }
      VStack(alignment: .leading, spacing: 2) {
        Text(isCheatPage ? "Cheats" : menu.page == .settings ? "Quick Settings" : "Paused")
          .font(.system(size: 21 * textScale, weight: .semibold, design: .rounded))
          .fixedSize(horizontal: false, vertical: true)
        Text(menu.title)
          .font(.system(size: 12 * textScale))
          .foregroundStyle(.white.opacity(0.7))
          .lineLimit(layout.sidebar ? 3 : 1)
          .truncationMode(.middle)
          .help(menu.title)
      }
    }.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 4)
  }

  // SwiftUI measures both labels at their natural width before choosing
  // whether the two buttons can share a row.
  private func pair<Content: View>(@ViewBuilder _ buttons: () -> Content) -> some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: layout.rowGap) { buttons() }
      VStack(spacing: layout.rowGap) { buttons() }
    }
  }

  @ViewBuilder private var mainPage: some View {
    action(.resume, "Resume", "play.fill")
    VStack(spacing: layout.rowGap) {
      stepper(
        .slot, title: "Slot \(menu.slot)",
        value: menu.saved?.formatted(date: .abbreviated, time: .shortened) ?? "Empty")
      pair {
        action(.save, "Save State", "square.and.arrow.down")
        action(.load, "Load State", "square.and.arrow.up")
          .disabled(menu.saved == nil)
          .opacity(menu.saved == nil ? 0.72 : 1)
      }
    }
    VStack(spacing: layout.rowGap) {
      action(.capture, "Take Screenshot", "camera")
      action(.settings, "Quick Settings", "slider.horizontal.3")
      if menu.cheatLoader != nil {
        action(.cheats, "Cheats", "wand.and.stars")
      }
    }
    Divider()
    action(.exit, "Return to Library", "books.vertical")
  }

  @ViewBuilder private var cheatsPage: some View {
    if let book = menu.book {
      if case .variants(let i) = menu.page {
        Text(book.entries[i].label).fontWeight(.semibold).fixedSize(
          horizontal: false, vertical: true)
      } else {
        Text(
          book.entries.isEmpty
            ? "No matching codes. Add a custom cheat from the library."
            : "\(book.count) enabled · Changes are saved for this game. Cheats may affect saves."
        )
        .font(.system(size: 12 * textScale)).foregroundStyle(.secondary).fixedSize(
          horizontal: false, vertical: true)
      }
      VStack(spacing: layout.rowGap) {
        if menu.pageCount > 1 {
          stepper(.cheatPage, title: "Page", value: "\(menu.cheatPage+1) of \(menu.pageCount)")
        }
        if case .variants(let i) = menu.page {
          let choice = book.option(book.entries[i])
          let variants = menu.variants
          ForEach(menu.visibleRows, id: \.self) { j in
            let value = j == 0 ? nil : variants[j - 1]
            action(.option(j), value ?? "Off", value == choice ? "checkmark.circle.fill" : "circle")
          }
        } else {
          ForEach(menu.visibleRows, id: \.self) { i in
            let entry = book.entries[i]
            let enabled = book.enabled(entry)
            if entry.options == nil {
              action(
                .cheat(i), entry.label, entry.needsButton ? "bolt.fill" : "wand.and.stars",
                on: enabled)
            } else {
              action(
                .cheat(i), entry.label + " · " + (book.option(entry) ?? "Off"),
                enabled ? "checkmark.circle.fill" : "list.bullet")
            }
            if menu.focus == .cheat(i), !entry.instructions.isEmpty {
              Text(entry.instructions).font(.system(size: 12 * textScale))
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
            }
          }
        }
      }
      if menu.page == .cheats {
        if book.hasButton { action(.cheatButton, "Press GameShark Button", "bolt.fill") }
        if book.count > 0 { action(.disableCheats, "Disable All", "switch.2") }
      }
    }
    action(.back, "Back", "chevron.left")
  }

  @ViewBuilder private var settingsPage: some View {
    Text("Changes apply to this session only.")
      .font(.system(size: 12 * textScale)).foregroundStyle(.secondary).padding(.horizontal, 5)
    VStack(spacing: layout.rowGap) {
      stepper(.volume, title: "Volume", value: "\(menu.volume)%")
      action(.frameRate, "Show Frame Rate", "speedometer", on: menu.frameRate)
      action(.speed, "Fast Forward", "forward.fill", on: menu.fastForward)
      action(.rumble, "Controller Rumble", "gamecontroller", on: menu.rumble)
    }
    Divider()
    action(.back, "Back", "chevron.left")
  }

  @ViewBuilder private func confirmation(_ item: Item) -> some View {
    let exit = item == .exit
    let save = item == .save
    let title =
      exit ? "Return to Library?" : save ? "Replace slot \(menu.slot)?" : "Load slot \(menu.slot)?"
    let detail =
      exit
      ? "The game will close. Any progress since your last save will be lost."
      : save
        ? "This replaces the state saved in this slot."
        : "Loading replaces your current progress with the saved state."
    VStack(alignment: .leading, spacing: 7) {
      Text(title).font(.system(size: 16 * textScale, weight: .bold))
      Text(detail).font(.system(size: 13 * textScale)).foregroundStyle(.secondary).fixedSize(
        horizontal: false, vertical: true)
    }.padding(6)
    pair {
      action(.cancel, "Cancel", "xmark")
      action(
        .confirm, exit ? "End Game" : save ? "Replace" : "Load", exit ? "stop.fill" : "checkmark")
    }
  }

  @ViewBuilder private var hints: some View {
    Label("Move", systemImage: menu.usingPad ? "dpad" : "arrowkeys")
    Label("Choose", systemImage: menu.usingPad ? menu.chooseIcon : "return")
    Label(
      menu.page == .main ? "Resume" : "Back", systemImage: menu.usingPad ? menu.backIcon : "escape")
  }

  @ViewBuilder private var footer: some View {
    if let message = menu.message {
      Label(message, systemImage: menu.failed ? "exclamationmark.circle" : "checkmark.circle.fill")
        .font(.system(size: 12 * textScale)).foregroundStyle(menu.failed ? danger : mint)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: layout.sidebar ? .leading : .center)
    } else {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 14 * layout.scale) { hints }
        VStack(alignment: .leading, spacing: 6) { hints }
      }
      .font(.system(size: 11 * textScale, weight: .medium))
      .foregroundStyle(.white.opacity(0.72))
      .labelStyle(CompactLabel())
      .frame(maxWidth: .infinity, alignment: layout.sidebar ? .leading : .center)
    }
  }

  // A stationary mouse can be over a button when a page opens. Keep
  // hover separate so keyboard and controller confirmation starts on Cancel.
  @State private var hovered: Item?
  private var row: RoundedRectangle { .init(cornerRadius: 11 * layout.scale) }

  private func action(_ item: Item, _ label: String, _ icon: String, on: Bool? = nil) -> some View {
    let focused = menu.focus == item
    let tint = item == .confirm ? danger : mint
    return Button {
      menu.activate(item)
    } label: {
      HStack(spacing: 8 * layout.scale) {
        if layout.width >= 230 {
          Image(systemName: icon).frame(width: 20 * layout.scale).font(
            .system(size: 15 * textScale, weight: .semibold))
        }
        Text(label).fixedSize(horizontal: false, vertical: true).multilineTextAlignment(.leading)
        Spacer(minLength: 0)
        if let on {
          Capsule().fill(focused ? ink.opacity(0.32) : on ? mint : Color.white.opacity(0.22))
            .frame(width: 32 * layout.scale, height: 19 * layout.scale)
            .overlay(alignment: on ? .trailing : .leading) {
              Circle().fill(focused || !on ? .white : ink).frame(
                width: 15 * layout.scale, height: 15 * layout.scale
              ).padding(2 * layout.scale)
            }
        } else if item == .settings || item == .cheats {
          Image(systemName: "chevron.right").font(.caption.bold())
        }
      }
      .padding(.horizontal, min(12 * layout.scale, layout.width * 0.04))
      .padding(.vertical, 5)
      .frame(maxWidth: .infinity, minHeight: layout.rowHeight)
      .foregroundStyle(focused ? ink : item == .confirm ? danger : .white)
      .background(
        focused ? tint : .white.opacity(hovered == item ? 0.14 : 0.065), in: row
      )
      .contentShape(.rect)
    }
    .buttonStyle(.plain)
    .focusable(false)
    .accessibilityValue(on.map { $0 ? "On" : "Off" } ?? "")
    .accessibilityAddTraits(focused ? .isSelected : [])
    .onHover { inside in
      if inside { hovered = item } else if hovered == item { hovered = nil }
    }
    .id(item)
  }

  private func stepper(_ item: Item, title: String, value: String) -> some View {
    let focused = menu.focus == item
    let label = Text(title).fontWeight(.semibold).monospacedDigit()
    let detail = Text(value).font(.system(size: 12 * textScale)).foregroundStyle(
      .white.opacity(0.80))
    return HStack(spacing: 4) {
      adjust(item, next: false)
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 6) {
          label
          Spacer(minLength: 0)
          detail
        }
        VStack(spacing: 2) {
          label
          detail.multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
        }
        .padding(.vertical, 6)
        .frame(maxWidth: .infinity)
      }
      adjust(item, next: true)
    }
    .frame(minHeight: layout.rowHeight)
    .background(focused ? mint.opacity(0.15) : .white.opacity(0.065), in: row)
    .overlay { row.strokeBorder(focused ? mint : .clear, lineWidth: 1.5) }
    .id(item)
  }

  private func adjust(_ item: Item, next: Bool) -> some View {
    let slot = item != .volume
    return Button {
      menu.focus = item
      menu.handle(next ? .right : .left)
    } label: {
      Image(
        systemName: slot ? (next ? "chevron.right" : "chevron.left") : (next ? "plus" : "minus")
      )
      .font(.system(size: 13 * textScale, weight: .semibold)).foregroundStyle(mint)
      .frame(width: layout.rowHeight, height: layout.rowHeight).contentShape(.rect)
    }
    .buttonStyle(.plain)
    .focusable(false)
    .accessibilityLabel(
      item == .cheatPage
        ? (next ? "Next page" : "Previous page")
        : slot ? (next ? "Next slot" : "Previous slot") : (next ? "Raise volume" : "Lower volume"))
  }
}

private struct CompactLabel: LabelStyle {
  func makeBody(configuration: Configuration) -> some View {
    HStack(spacing: 4) {
      configuration.icon
      configuration.title
    }
  }
}
