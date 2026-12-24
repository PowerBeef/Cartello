import SwiftUI

extension Scene {
  func initialSize(width: CGFloat, height: CGFloat) -> some Scene {
    defaultWindowPlacement { _, context in
      // WindowPlacement includes the title bar. Leave a small margin around the window.
      let available = context.defaultDisplay.visibleRect.insetBy(dx: 20, dy: 20)
      return WindowPlacement(
        width: min(width, available.width),
        height: min(height, available.height))
    }
  }
}

// Track the actual window, including a restored window or one moved to another display.
struct WindowMonitor: NSViewRepresentable {
  final class Anchor: NSView {
    private var fit: WindowFit?

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      fit = window.map { WindowFit($0) }
    }
  }

  func makeNSView(context: Context) -> Anchor { Anchor() }
  func updateNSView(_ view: Anchor, context: Context) {}
}

// Keep the full label when a picker or slider needs its own line.
struct AdaptiveField<Content: View>: View {
  let title: String
  let content: Content

  init(_ title: String, @ViewBuilder content: () -> Content) {
    self.title = title
    self.content = content()
  }

  var body: some View {
    ViewThatFits(in: .horizontal) {
      HStack {
        Text(title)
        Spacer(minLength: 12)
        content
      }
      VStack(alignment: .leading, spacing: 6) {
        Text(title)
        content.frame(maxWidth: .infinity, alignment: .leading)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }
}
