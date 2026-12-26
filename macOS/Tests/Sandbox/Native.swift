// Disposable sandboxed launcher for the complete synthetic worker.
// All inputs are signed resources. The launcher accepts no paths or ROMs.
import CryptoKit
import Foundation

func exercise() throws {
    let manager = FileManager.default
    let app = Bundle.main
    let resources = app.resourceURL!
    let directory = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try manager.createDirectory(at: directory, withIntermediateDirectories: false)
    defer { try? manager.removeItem(at: directory) }
    try Data().write(to: directory.appendingPathComponent(".cartello-test"))
    for name in ["test.z64", "pad.bin"] {
        try manager.copyItem(at: resources.appendingPathComponent(name),
                            to: directory.appendingPathComponent(name))
    }

    func player(_ name: String) -> Process {
        let task = Process()
        task.executableURL = app.executableURL!.deletingLastPathComponent().appendingPathComponent(name)
        task.arguments = ["8"]
        task.currentDirectoryURL = directory
        task.environment = [
            "PATH": "/usr/bin:/bin", "HOME": directory.path, "TMPDIR": manager.temporaryDirectory.path,
            "CARTELLO_TEST_DATA": directory.path, "CARTELLO_TEST_BEHAVIOR": "90",
            "CARTELLO_TEST_METALLIB": resources.appendingPathComponent("probe.metallib").path
        ]
        return task
    }

    // A failed launch must leave the signed launcher able to start the real
    // worker in the same directory, with no spurious save or output files.
    let before = try manager.contentsOfDirectory(atPath: directory.path).sorted()
    do {
        try player("MissingPlayer").run()
        throw CocoaError(.executableLoad)
    } catch let error as CocoaError where error.code == .fileNoSuchFile {
        print("MISSING rejected")
    }
    let after = try manager.contentsOfDirectory(atPath: directory.path).sorted()
    guard after == before else { throw CocoaError(.fileWriteUnknown) }

    let task = player("CartelloPlayer")
    try task.run()
    task.waitUntilExit()
    guard task.terminationReason == .exit, task.terminationStatus == 0 else {
        throw CocoaError(.executableLoad)
    }
    for name in ["behavior.txt", "surface.bin", "filtered.bin"] {
        let bytes = try Data(contentsOf: directory.appendingPathComponent(name), options: .mappedIfSafe)
        let digest = SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
        print("CHECK", name, digest)
    }
}

do {
    try exercise()
} catch {
    print("Probe failed", error)
    exit(1)
}
