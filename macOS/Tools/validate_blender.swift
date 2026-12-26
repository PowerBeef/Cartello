// Developer probe. Compile the actual Metal divider and exercise all color lanes.
import Foundation
import Metal

let source = try String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8)
let expected = FileHandle.standardInput.readDataToEndOfFile()
let count = 15 * 2048
guard expected.count == count, let device = MTLCreateSystemDefaultDevice() else {
    fatalError("Expected Metal and the reachable part of the pinned blender table")
}
let probe = """

kernel void checkDivider(device uint *output [[buffer(0)]], uint i [[thread_position_in_grid]]) {
    int n = int(i & 2047u);
    int3 rgb = divideColor(int3(n, n ^ 2047, n ^ 1024), 1 + int(i >> 11));
    output[i] = uint(rgb.r) | (uint(rgb.g) << 8) | (uint(rgb.b) << 16);
}
"""
let options = MTLCompileOptions()
options.languageVersion = .version4_1
let library = try device.makeLibrary(source: source + probe, options: options)
guard let function = library.makeFunction(name: "checkDivider"),
      let data = device.makeBuffer(length: count * 4, options: .storageModeShared),
      let queue = device.makeCommandQueue(),
      let commands = queue.makeCommandBuffer(),
      let encoder = commands.makeComputeCommandEncoder()
else { fatalError("Cannot encode divider probe") }
let pipeline = try device.makeComputePipelineState(function: function)
encoder.setComputePipelineState(pipeline)
encoder.setBuffer(data, offset: 0, index: 0)
encoder.dispatchThreads(MTLSize(width: count, height: 1, depth: 1),
                        threadsPerThreadgroup: MTLSize(width: pipeline.threadExecutionWidth, height: 1, depth: 1))
encoder.endEncoding()
commands.commit()
commands.waitUntilCompleted()
guard commands.status == .completed else { fatalError("GPU probe failed") }
let results = data.contents().bindMemory(to: UInt32.self, capacity: count)
for index in 0..<count {
    let rgb = UInt32(expected[index]) | (UInt32(expected[index ^ 2047]) << 8)
        | (UInt32(expected[index ^ 1024]) << 16)
    if results[index] != rgb {
        fatalError("Mismatch for denominator \(1 + index / 2048), numerator \(index % 2048)")
    }
}
print("Verified \(count) divider inputs in each RGB lane on \(device.name)")
