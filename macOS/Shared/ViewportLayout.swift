import Foundation

// Use the point size of the current pane, independent of the display's
// backing pixels. Extra width on a short screen should not enlarge controls.
enum ViewportScale {
  static func automatic(in viewport: CGSize) -> CGFloat {
    let span = min(viewport.width, viewport.height * 1.6)
    return min(1.45, max(0.70, (max(0, span) / 800).squareRoot()))
  }

  static func text(for scale: CGFloat) -> CGFloat {
    max(0.92, 1 + (scale - 1) * 0.55)
  }
}

struct PauseLayout: Equatable {
  let width: CGFloat
  let maxHeight: CGFloat
  let sidebar: Bool
  let scale: CGFloat
  let inset: CGFloat
  let gap: CGFloat
  let rowHeight: CGFloat

  init(viewport: CGSize) {
    let width = max(0, viewport.width)
    let height = max(0, viewport.height)
    let margin = min(24, max(6, min(width, height) * 0.025))
    let available = max(0, width - 2 * margin)
    maxHeight = max(0, height - 2 * margin)

    // Move the heading and hints alongside the actions when height is
    // scarce. Keep one vertical control order for keyboard and controller.
    sidebar = maxHeight < 336 && available >= 500
    scale = max(0.9, ViewportScale.automatic(in: viewport))
    self.width = min(available, sidebar ? 552 : (366 * scale).rounded())
    let compact = maxHeight < 390
    inset = min(self.width * 0.05, compact ? 10 : (17 * scale).rounded())
    gap = compact ? 7 : (13 * scale).rounded()
    rowHeight = compact ? 34 : (40 * scale).rounded()
  }

  var textScale: CGFloat { ViewportScale.text(for: scale) }
  var rowGap: CGFloat { (5 * scale).rounded() }
  var radius: CGFloat { min(24 * scale, width / 12, maxHeight / 8) }
}
