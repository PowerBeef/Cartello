import Foundation

enum LibraryItemSize: String, CaseIterable {
  case automatic, small, medium, large, extraLarge

  static let preference = "libraryItemSize"

  var title: String {
    switch self {
    case .automatic: "Automatic"
    case .small: "Small"
    case .medium: "Medium"
    case .large: "Large"
    case .extraLarge: "Extra Large"
    }
  }

  fileprivate func scale(in viewport: CGSize, availableWidth: CGFloat) -> CGFloat {
    let smallest: CGFloat = 0.70
    // Compress the manual range in narrow panes so all four steps remain distinct.
    let largest = min(1.70, max(smallest, availableWidth / LibraryLayout.maximumTileWidth))
    let range = largest - smallest
    switch self {
    case .small: return smallest
    case .medium: return smallest + range * 0.30
    case .large: return smallest + range * 0.60
    case .extraLarge: return largest
    case .automatic:
      // Measure the actual pane in macOS points. Keep short ultrawide windows
      // from inheriting the scale of a full-height desktop.
      let span = min(viewport.width, viewport.height * 1.6)
      return min(1.45, max(smallest, (max(0, span) / 800).squareRoot()))
    }
  }
}

struct LibraryLayout {
  fileprivate static let maximumTileWidth: CGFloat = 240

  let columns: Int
  let maxWidth: CGFloat
  let inset: CGFloat
  let gap: CGFloat
  let scale: CGFloat
  let list: Bool

  init(viewport: CGSize, size: LibraryItemSize, list: Bool) {
    self.list = list
    inset = min(24, max(0, viewport.width * 0.03))
    let width = max(0, viewport.width - 2 * inset)
    let requested = size.scale(in: viewport, availableWidth: width)
    if list {
      columns = 1
      scale = requested
      maxWidth = 1060 * max(0.85, scale)
      gap = 10 * scale
    } else {
      // Fit whole columns, sharing spare space evenly. Cap expansion when the
      // next column doesn't fit, particularly for a single centered game.
      gap = 18 * requested
      let minimum = 192 * requested
      columns = max(1, Int((width + gap) / (minimum + gap)))
      let gutters = CGFloat(columns - 1) * gap
      let tile = min(Self.maximumTileWidth * requested, (width - gutters) / CGFloat(columns))
      maxWidth = CGFloat(columns) * tile + gutters
      scale = max(0.70, tile / 216)
    }
  }

  // Text and hit targets need a narrower range than the artwork.
  var textScale: CGFloat { max(0.92, 1 + (scale - 1) * 0.55) }
  var thumbnailWidth: CGFloat { (80 * scale).rounded() }
  var rowGap: CGFloat { list ? gap : 24 * scale }
}
