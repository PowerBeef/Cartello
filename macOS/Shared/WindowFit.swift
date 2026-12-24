import AppKit

// All measurements are in desktop points, including on a scaled Retina display.
// Only reduce an oversized window. Ordinary moves and live resizing stay native.
@MainActor
final class WindowFit: NSObject {
  private weak var window: NSWindow?
  private let preserveAspect: Bool

  init(_ window: NSWindow, preserveAspect: Bool = false) {
    self.window = window
    self.preserveAspect = preserveAspect
    super.init()
    let center = NotificationCenter.default
    for event in [
      NSWindow.didChangeScreenNotification, NSWindow.didExitFullScreenNotification,
      NSWindow.didDeminiaturizeNotification,
    ] {
      center.addObserver(self, selector: #selector(scheduleFit(_:)), name: event, object: window)
    }
    center.addObserver(
      self, selector: #selector(scheduleFit(_:)),
      name: NSApplication.didChangeScreenParametersNotification, object: nil)
    scheduleFit(nil)
  }

  @objc private func scheduleFit(_ notification: Notification?) {
    // Wait for AppKit to finish restoring the frame and updating the window's screen.
    DispatchQueue.main.async { [weak self] in self?.fit() }
  }

  private func fit() {
    guard let window, let screen = window.screen, window.styleMask.contains(.titled),
      !window.styleMask.contains(.fullScreen), !window.inLiveResize, !window.isMiniaturized
    else { return }
    let frame = window.frame
    let content = window.contentRect(forFrameRect: frame)
    let fitted = Self.fittedFrame(
      frame, content: content.size, visible: screen.visibleFrame, preserveAspect: preserveAspect)
    if frame != fitted {
      window.setFrame(fitted, display: true)
    }
  }

  nonisolated static func fittedFrame(
    _ frame: CGRect, content: CGSize, visible: CGRect, preserveAspect: Bool
  ) -> CGRect {
    guard visible.width > 0, visible.height > 0, content.width > 0, content.height > 0,
      frame.width > visible.width || frame.height > visible.height
    else { return frame }

    let chrome = CGSize(width: frame.width - content.width, height: frame.height - content.height)
    let width = visible.width - chrome.width
    let height = visible.height - chrome.height
    guard width > 0, height > 0 else { return frame }
    var size = CGSize(width: min(width, content.width), height: min(height, content.height))
    if preserveAspect {
      let scale = min(width / content.width, height / content.height)
      size = CGSize(width: floor(content.width * scale), height: floor(content.height * scale))
    }
    size.width += chrome.width
    size.height += chrome.height
    let x = min(max(frame.minX, visible.minX), visible.maxX - size.width)
    let y = min(max(frame.maxY - size.height, visible.minY), visible.maxY - size.height)
    return CGRect(origin: CGPoint(x: x, y: y), size: size)
  }
}
