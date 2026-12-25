import Foundation
import Observation

// Values 1...6 match the SDL key routing in parallel-rdp/interface.cpp.
enum MenuInput: UInt32 {
  case up = 1
  case down, left, right, select, back, toggle
}

// Track the same mapped N64 buttons for every controller family. A tap is
// recognized on release so the existing hold-and-press shortcuts still work.
struct MenuPad {
  private var previous: UInt32 = 0
  private var chord = false
  private var tap = false
  private var direction: MenuInput?
  private var repeatAfter = 0.0
  private var blocked: UInt32 = 0

  mutating func gameplay(_ value: UInt32) -> UInt32 {
    blocked &= value
    let word = value & ~blocked
    observe(word)
    return word
  }

  private mutating func observe(_ word: UInt32) {
    let shortcut = PadAction.shortcuts.mask
    if word & shortcut != 0 {
      if previous & shortcut == 0 { chord = false }
      let actions =
        PadAction.l.mask | PadAction.r.mask | PadAction.z.mask
        | PadAction.start.mask | PadAction.cLeft.mask | PadAction.b.mask
      if word & actions != 0 { chord = true }
    } else if previous & shortcut != 0 && !chord {
      tap = true
    }
    previous = word
  }

  mutating func reset(holding word: UInt32) {
    self = MenuPad()
    // Require release of the button that dismissed or opened the overlay.
    blocked = word & 0xffff
  }

  mutating func sample(_ value: UInt32, menu: Bool, now: TimeInterval) -> MenuInput? {
    let old = previous
    let word = gameplay(value)
    if tap {
      tap = false
      return .toggle
    }
    guard menu, word & PadAction.shortcuts.mask == 0 else { return nil }
    let new = word & ~old
    if new & PadAction.b.mask != 0 { return .back }
    if new & PadAction.a.mask != 0 { return .select }
    if new & PadAction.l.mask != 0 { return .left }
    if new & PadAction.r.mask != 0 { return .right }
    let x = Int(Int8(truncatingIfNeeded: word >> 16))
    let y = Int(Int8(truncatingIfNeeded: word >> 24))
    let key: MenuInput?
    if word & PadAction.dUp.mask != 0 {
      key = .up
    } else if word & PadAction.dDown.mask != 0 {
      key = .down
    } else if word & PadAction.dLeft.mask != 0 {
      key = .left
    } else if word & PadAction.dRight.mask != 0 {
      key = .right
    } else if max(abs(x), abs(y)) < 42 {
      key = nil
    } else if abs(y) >= abs(x) {
      key = y > 0 ? .up : .down
    } else {
      key = x > 0 ? .right : .left
    }
    if key != direction {
      direction = key
      repeatAfter = now + 0.38
      return key
    }
    guard key != nil, now >= repeatAfter else { return nil }
    repeatAfter = now + 0.12
    return key
  }
}

@MainActor @Observable
final class PauseMenu {
  enum Item: Hashable {
    case resume, slot, save, load, capture, settings, exit
    case volume, frameRate, speed, rumble, back
    case cancel, confirm
    case cheats, cheatPage, cheatButton, disableCheats
    case cheat(Int)
    case option(Int)
  }
  enum Page: Equatable {
    case main, settings, cheats
    case variants(Int)
    case confirm(Item)
  }
  let title: String
  var page = Page.main
  var focus = Item.resume
  var volume = 100
  var frameRate = false
  var fastForward = false
  var rumble: Bool
  var slot = 0
  var saved: Date?
  var usingPad = false
  var chooseIcon = "a.circle"
  var backIcon = "b.circle"
  var message: String?
  var failed = false
  @ObservationIgnored var pending: GameCommand?

  let cheatLoader: (() throws -> CheatBook)?
  private(set) var book: CheatBook?
  private(set) var cheatPage = 0
  private(set) var variants: [String] = []
  static let pageSize = 5

  init(title: String, rumble: Bool, cheatLoader: (() throws -> CheatBook)? = nil) {
    self.cheatLoader = cheatLoader
    self.title = title
    self.rumble = rumble
  }

  var items: [Item] {
    switch page {
    case .main:
      var choices: [Item] = [.resume, .slot, .save]
      if saved != nil { choices.append(.load) }
      choices += [.capture, .settings]
      if cheatLoader != nil { choices.append(.cheats) }
      return choices + [.exit]
    case .cheats, .variants:
      var rows: [Item] = pageCount > 1 ? [.cheatPage] : []
      if page == .cheats {
        rows += visibleRows.map(Item.cheat)
        if book?.hasButton == true { rows.append(.cheatButton) }
        if book?.count != 0 { rows.append(.disableCheats) }
      } else {
        rows += visibleRows.map(Item.option)
      }
      return rows + [.back]
    case .settings: return [.volume, .frameRate, .speed, .rumble, .back]
    case .confirm: return [.cancel, .confirm]
    }
  }

  func updateSlot(_ index: Int, modified: Int64, result: Int32) {
    if slot != index {
      if case .confirm(let item) = page, item != .exit { back() }
      slot = index
      message = nil
    }
    saved = modified > 0 ? Date(timeIntervalSince1970: Double(modified)) : nil
    if focus == .load && saved == nil { focus = .save }
    switch result {
    case 1: notify("Saved to slot \(slot)")
    case -1: notify("Save failed. Check disk space and permissions.", failed: true)
    case -2: notify("Couldn’t load the saved state.", failed: true)
    default: break
    }
  }

  func notify(_ text: String, failed: Bool = false) {
    self.failed = failed
    message = text
  }

  func handle(_ input: MenuInput) {
    switch input {
    case .toggle: pending = .pause
    case .back: back()
    case .select: activate(focus)
    case .up, .down:
      let rows = items
      guard let index = rows.firstIndex(of: focus) else { return }
      focus = rows[(index + (input == .up ? -1 : 1) + rows.count) % rows.count]
    case .left, .right:
      let next = input == .right
      switch focus {
      case .cheatPage, .cheat, .option: turnPage(forward: next)
      case .volume: pending = next ? .volumeUp : .volumeDown
      case .slot: pending = next ? .nextSlot : .previousSlot
      case .save, .load: focus = next && saved != nil ? .load : .save
      case .cancel, .confirm: focus = next ? .confirm : .cancel
      case .speed where next != fastForward: pending = .fastForward
      case .frameRate where next != frameRate: pending = .frameRate
      case .rumble: rumble = next
      default: break
      }
    }
  }

  func activate(_ item: Item) {
    guard items.contains(item) else { return }
    focus = item
    message = nil
    switch item {
    case .cheats:
      do {
        book = try cheatLoader?()
        page = .cheats
        cheatPage = 0
        focus = book?.entries.isEmpty == false ? .cheat(0) : .back
      } catch { notify(error.localizedDescription, failed: true) }
    case .cheatPage: turnPage(forward: true)
    case .cheat(let i):
      guard let book else { return }
      let entry = book.entries[i]
      if entry.options != nil {
        variants = entry.choices
        let selected =
          book.option(entry).flatMap { variants.firstIndex(of: $0) }.map { $0 + 1 } ?? 0
        page = .variants(i)
        cheatPage = selected / Self.pageSize
        focus = .option(selected)
      } else {
        changeCheats { $0.select(entry, on: !book.enabled(entry)) }
      }
    case .option(let index):
      guard case .variants(let i) = page, let entry = book?.entries[i] else { return }
      let value = index == 0 ? nil : variants[index - 1]
      back()
      changeCheats { $0.select(entry, on: index != 0, option: value) }
    case .disableCheats:
      changeCheats { $0.disableAll() }
      focus = .back
    case .cheatButton:
      pending = .cheatButton
      notify("GameShark button pressed")
    case .resume: pending = .pause
    case .slot: pending = .nextSlot
    case .save where saved == nil: pending = .save
    case .save, .load, .exit:
      page = .confirm(item)
      focus = .cancel
    case .confirm:
      guard case .confirm(let action) = page else { return }
      switch action {
      case .save: pending = .save
      case .load: pending = .load
      case .exit: pending = .stop
      default: return
      }
      back()
    case .capture: pending = .capture
    case .settings:
      page = .settings
      focus = .volume
    case .volume: pending = .volumeUp
    case .speed: pending = .fastForward
    case .rumble: rumble.toggle()
    case .frameRate: pending = .frameRate
    case .back, .cancel: back()
    }
  }

  private func back() {
    switch page {
    case .main: pending = .pause
    case .cheats: focus = .cheats
    case .variants(let index):
      page = .cheats
      cheatPage = index / Self.pageSize
      focus = .cheat(index)
      message = nil
      return
    case .settings: focus = .settings
    case .confirm(let item): focus = item
    }
    page = .main
    message = nil
  }
}

extension PauseMenu {
  private var rowCount: Int {
    page == .cheats ? book?.entries.count ?? 0 : variants.count + 1
  }

  var pageCount: Int { max(1, (rowCount + Self.pageSize - 1) / Self.pageSize) }

  var visibleRows: Range<Int> {
    let start = cheatPage * Self.pageSize
    return start..<min(start + Self.pageSize, rowCount)
  }

  private func turnPage(forward: Bool) {
    guard pageCount > 1 else { return }
    message = nil
    cheatPage = (cheatPage + (forward ? 1 : -1) + pageCount) % pageCount
    if focus != .cheatPage {
      focus = page == .cheats ? .cheat(visibleRows.lowerBound) : .option(visibleRows.lowerBound)
    }
  }

  private func changeCheats(_ edit: (inout CheatBook) -> Void) {
    guard var next = book else { return }
    edit(&next)
    do {
      try next.save()
      book = next
      pending = .reloadCheats
    } catch {
      notify("Can’t save cheats. Check disk space and permissions.", failed: true)
    }
  }
}
