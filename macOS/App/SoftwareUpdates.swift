#if !CARTELLO_INTERNAL
  import Sparkle
  import SwiftUI

  @MainActor @Observable
  final class SoftwareUpdates: NSObject, SPUUpdaterDelegate {
    let version =
      Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
    let trusted = Bundle.main.object(forInfoDictionaryKey: "SUPublicEDKey") != nil
    let enabled: Bool = {
      guard ProcessInfo.processInfo.environment["CARTELLO_TEST_DATA"] == nil,
        let folder = Bundle.main.executableURL?.deletingLastPathComponent()
      else { return false }
      return !["portable.txt", "portable_data"].contains {
        FileManager.default.fileExists(atPath: folder.appending(path: $0).path)
      }
    }()
    private let defaults = UserDefaults.standard
    private var dateKey: String { trusted ? "lastSignedUpdateCheck" : "lastSourceUpdateCheck" }
    private(set) var available: String?
    private(set) var checking = false
    private(set) var failed = false
    private(set) var lastCheck: Date?
    @ObservationIgnored private var controller: SPUStandardUpdaterController?
    @ObservationIgnored private weak var reviewing: Library?
    var automatic = true {
      didSet {
        defaults.set(automatic, forKey: "checkForUpdatesAutomatically")
        if !automatic { available = nil }
      }
    }

    override init() {
      super.init()
      automatic = defaults.object(forKey: "checkForUpdatesAutomatically") as? Bool ?? true
      lastCheck = defaults.object(forKey: dateKey) as? Date
    }

    var status: String {
      if checking { return "Checking for updates…" }
      if failed { return "Couldn’t check for updates. Try again later." }
      if let available { return "Cartello \(UpdatePolicy.displayVersion(available)) is available." }
      if let lastCheck {
        return "Last checked \(lastCheck.formatted(date: .abbreviated, time: .shortened))."
      }
      return automatic
        ? "Checks GitHub once a day while the library is open." : "Automatic checks are off."
    }

    func schedule(in library: Library) async {
      guard enabled, automatic else { return }
      while !Task.isCancelled {
        let delay = UpdatePolicy.delay(since: lastCheck, failed: failed)
        do { try await Task.sleep(for: .seconds(max(3, delay))) } catch { return }
        guard automatic, library.canUpdate else { return }
        if !checking && UpdatePolicy.delay(since: lastCheck, failed: failed) == 0 {
          check(in: library, manual: false)
        }
        do { try await Task.sleep(for: .seconds(60)) } catch { return }
      }
    }

    func later() {
      available = nil
      complete()
    }

    func check(in library: Library, manual: Bool = true) {
      // Bring a minimized review window back without starting a second session.
      if manual, reviewing === library {
        controller?.checkForUpdates(nil)
        return
      }
      guard enabled, !checking, library.canUpdate else { return }
      if !trusted {
        checking = true
        Task {
          do {
            let release = try await UpdatePolicy.latest(current: version)
            available = automatic || manual ? release : nil
            complete()
          } catch {
            complete(failure: true)
          }
          if manual && library.canUpdate { showSourceResult() }
        }
        return
      }

      // Probe silently. Only a deliberate user action opens Sparkle's native
      // release notes, approval, progress and relaunch windows.
      do {
        if controller == nil {
          let driver = SPUStandardUpdaterController(
            startingUpdater: false, updaterDelegate: self, userDriverDelegate: nil)
          try driver.updater.start()
          controller = driver
        }
        guard let updater = controller?.updater, updater.canCheckForUpdates else { return }
        checking = true
        if manual {
          reviewing = library
          library.reviewingUpdate = true
          updater.checkForUpdates()
        } else {
          updater.checkForUpdateInformation()
        }
      } catch {
        complete(failure: true)
        if manual { NSApp.presentError(error) }
      }
    }

    private func showSourceResult() {
      let alert = NSAlert()
      if let available {
        alert.messageText = "Cartello \(UpdatePolicy.displayVersion(available)) is available"
        alert.informativeText =
          "You’re running a local build. Download the official Mac app from GitHub to install updates in Cartello."
        alert.addButton(withTitle: "View Release")
        alert.addButton(withTitle: "Later")
        if alert.runModal() == .alertFirstButtonReturn { openRelease(available) } else { later() }
      } else {
        alert.messageText = failed ? "Couldn’t check for updates" : "No newer release available"
        alert.informativeText =
          failed
          ? "Check your connection and try again later."
          : "You’re using Cartello \(UpdatePolicy.displayVersion(version))."
        alert.runModal()
      }
    }

    func review(in library: Library) {
      guard library.canUpdate, let available else { return }
      if trusted { check(in: library) } else { openRelease(available) }
    }

    private func openRelease(_ version: String) {
      guard UpdatePolicy.newer(version, than: self.version),
        let url = URL(string: "\(UpdatePolicy.releases)/tag/v\(version)")
      else { return }
      NSWorkspace.shared.open(url)
    }

    private func complete(failure: Bool = false) {
      checking = false
      failed = failure
      if failure { available = nil }
      lastCheck = .now
      // Re-discover an outstanding offer after a relaunch. Never persist an
      // unsigned offer as an installable update.
      if failure || available != nil {
        defaults.removeObject(forKey: dateKey)
      } else {
        defaults.set(lastCheck, forKey: dateKey)
      }
    }

    func updater(
      _ updater: SPUUpdater, shouldProceedWithUpdate item: SUAppcastItem,
      updateCheck: SPUUpdateCheck
    ) throws {
      guard UpdatePolicy.accepts(item.fileURL, version: item.displayVersionString, current: version)
      else { throw URLError(.unsupportedURL) }
    }

    func updater(_ updater: SPUUpdater, didFindValidUpdate item: SUAppcastItem) {
      if automatic && reviewing == nil
        && UpdatePolicy.accepts(item.fileURL, version: item.displayVersionString, current: version)
      {
        available = item.displayVersionString
      }
    }

    func updaterDidNotFindUpdate(_ updater: SPUUpdater, error: Error) { available = nil }

    func updater(
      _ updater: SPUUpdater, didFinishUpdateCycleFor check: SPUUpdateCheck,
      error: Error?
    ) {
      if let reviewing {
        reviewing.reviewingUpdate = false
        self.reviewing = nil
        available = nil
      }
      let issue = error as NSError?
      let normalCodes = [SUError.noUpdateError, SUError.installationCanceledError].map {
        Int($0.rawValue)
      }
      let normal = issue?.domain == SUSparkleErrorDomain && normalCodes.contains(issue?.code ?? 0)
      complete(failure: issue != nil && !normal)
    }
  }

  struct UpdateNotice: View {
    let library: Library
    let updates: SoftwareUpdates
    let version: String

    var body: some View {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 12) {
          title
          Spacer(minLength: 0)
          actions
        }
        VStack(alignment: .leading, spacing: 8) {
          title
          HStack {
            Spacer()
            actions
          }
        }
      }
      .padding(.horizontal, 16).padding(.vertical, 11)
      .background(.regularMaterial)
      .overlay(alignment: .top) { Divider() }
    }

    private var title: some View {
      Label(
        "Cartello \(UpdatePolicy.displayVersion(version)) is available",
        systemImage: "arrow.down.circle.fill"
      )
      .font(.headline).foregroundStyle(.primary, Color.accentColor)
      .fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder private var actions: some View {
      Button("Later") { updates.later() }
      Button(updates.trusted ? "Review Update…" : "View Release") { updates.review(in: library) }
        .buttonStyle(.borderedProminent)
    }
  }
#endif
