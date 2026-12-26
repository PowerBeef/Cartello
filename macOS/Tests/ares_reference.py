"""Build the isolated, pinned ares reference. No Cartello driver or app is an input."""
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
REV = '0aafd85789215e84e1e43415c07d4c88461b7899'
ADAPTER = Path(__file__).with_name('Ares') / 'main.cpp'
LAB = ROOT / 'target/lab/ares-reference'
LIB = Path('source/.deps/ares-deps-macos-universal/lib/libMoltenVK.dylib')
LIB_HASH = 'd0a323384b6678cb60f7c5789beaac4c027aaab844f7c4e1b4fa89cd6a84bc9a'
EXE = Path('native/Release/cartello-ares')
CMAKE = """add_executable(cartello-ares comparison.cpp)
target_compile_definitions(cartello-ares PRIVATE MIA_LIBRARY)
target_link_libraries(cartello-ares PRIVATE ares::mia ares::ares ares::nall)
target_include_directories(cartello-ares PRIVATE ${CMAKE_SOURCE_DIR} ${CMAKE_SOURCE_DIR}/thirdparty $<TARGET_PROPERTY:ares,INCLUDE_DIRECTORIES>)
"""


def sha(data):
    return hashlib.sha256(data).hexdigest()


def stamp():
    return sha(ADAPTER.read_bytes() + Path(__file__).read_bytes())


def prepare(src, adapter):
    def event(mask, name, args="0, 0, 0"):
        return ("{ extern void cartelloEdge(unsigned, const char*, unsigned, unsigned, unsigned); "
                f'cartelloEdge({mask}, "{name}", {args}); }}')

    # Passive counters only. No hook sets emulated state, changes a queue
    # deadline or supplies a reference value to the core.
    edits = [
        ("ares/n64/cpu/cpu.cpp", "  auto clocks = Thread::clock;",
         "  auto clocks = Thread::clock;\n  extern unsigned long long cartelloSynchronizing;\n"
         "  cartelloSynchronizing = clocks >> 1;"),
        ("ares/n64/cpu/cpu.cpp", "  profile.cpuCycles += clocks;",
         "  profile.cpuCycles += clocks;\n  cartelloSynchronizing = 0;"),
        ("ares/n64/cpu/cpu.cpp", "  instructionPrologue(ipu.pc, *data);",
         "  extern void cartelloInstruction(unsigned, unsigned);\n  cartelloInstruction(ipu.pc, *data);\n"
         "  instructionPrologue(ipu.pc, *data);"),
        ("ares/n64/cpu/exceptions.cpp", "  self.debugger.exception(code);",
         '  ' + event(1, "EXC", "code, self.ipu.pc, self.scc.status.exceptionLevel") +
         "\n  if (code >= 1 && code <= 5) " +
         event(1, "VADDR", "self.scc.badVirtualAddress, self.scc.badVirtualAddress >> 32, self.ipu.pc") +
         "\n  self.debugger.exception(code);"),
        ("ares/n64/cpu/interpreter-scc.cpp", "auto CPU::ERET() -> void {",
         "auto CPU::ERET() -> void {\n  " + event(1, "ERET", "ipu.pc, scc.epc, 0")),
        ("ares/n64/cpu/interpreter-scc.cpp", "    scc.count = data.bit(0,31) << 1;",
         "    " + event(1, "COUNT", "data.bit(0,31), 0, 0") + "\n    scc.count = data.bit(0,31) << 1;"),
        ("ares/n64/vulkan/vulkan.cpp", "    if(code >= 8) {",
         "    extern void cartelloPacket(const u32*, unsigned);\n"
         "    cartelloPacket(buffer + queueOffset * 2, length * 2);\n    if(code >= 8) {"),
        ("ares/n64/vulkan/vulkan.cpp", "      rdp.syncFull();",
         "      extern void cartelloSynced();\n      cartelloSynced();\n      rdp.syncFull();"),
        ("ares/n64/pi/io.cpp", "    dmaRead();",
         "    " + event(65, "PI_OUT", "io.pbusAddress, io.readLength + 1, io.dramAddress") +
         "\n    dmaRead();"),
        ("ares/n64/pi/bus.hpp", "  io.ioBusy = 1;",
         "  " + event(65, "PIO", "address >= 0x10000000 ? 1 : 2, 2, 0") + "\n  io.ioBusy = 1;"),
        ("ares/n64/mi/mi.cpp", "  debugger.interrupt((u32)source);",
         "  " + event(127, "IRQ", "1u << unsigned(source), 0, 0") + "\n  debugger.interrupt((u32)source);"),
        ("ares/n64/mi/mi.cpp", "auto MI::lower(IRQ source) -> void {",
         "auto MI::lower(IRQ source) -> void {\n  " + event(127, "ACK", "1u << unsigned(source), 0, 0")),
        ("ares/n64/rsp/io.cpp", "    //SP_STATUS\n    if(data.bit( 0)",
         "    //SP_STATUS\n    " + event(2, "SP", "data_, unsigned(&thread == this), dmem.read<Word>(0xfc0)") +
         "\n    if(status.halted && data.bit(0) && !data.bit(1)) { " +
         event(2, "GO", "dmem.read<Word>(0xfc0), dmem.read<Word>(0xfc4), dmem.read<Word>(0xff0)") +
         " extern void cartelloTask(bool,unsigned,unsigned);"
         " cartelloTask(dmem.read<Word>(0xfc0)==2,dmem.read<Word>(0xff0),dmem.read<Word>(0xff4)); }"
         "\n    if(data.bit( 0)"),
        ("ares/n64/rsp/dma.cpp", "        rdram.ram.write<Word>(dma.current.dramAddress + 0, dataLo, RBusDevice::SP_DMA);",
         "        extern void cartelloTaskWrite(unsigned,unsigned,unsigned);\n"
         "        cartelloTaskWrite(dma.current.dramAddress,dataLo,dataHi);\n"
         "        rdram.ram.write<Word>(dma.current.dramAddress + 0, dataLo, RBusDevice::SP_DMA);"),
        ("ares/n64/rsp/dma.cpp", "        rdram.ram.write<Dual>(dma.current.dramAddress, data, RBusDevice::SP_DMA);",
         "        extern void cartelloTaskWrite(unsigned,unsigned,unsigned);\n"
         "        cartelloTaskWrite(dma.current.dramAddress,data>>32,data);\n"
         "        rdram.ram.write<Dual>(dma.current.dramAddress, data, RBusDevice::SP_DMA);"),
        ("ares/n64/rsp/interpreter-ipu.cpp", "  status.broken = 1;",
         "  status.broken = 1;\n  " + event(2, "BREAK",
          "unsigned(status.signal[0]) | unsigned(status.signal[1]) << 1 | unsigned(status.signal[2]) << 2, "
          "status.interruptOnBreak, dmem.read<Word>(0xfc0)") +
         " extern void cartelloTaskEnd(); cartelloTaskEnd();"),
        ("ares/n64/ai/io.cpp", "  debugger.io(Read, address, data);",
         "  if (address == 1) " + event(4, "AL", "data, io.dmaCount, cpu.ipu.pc") +
         "\n  debugger.io(Read, address, data);"),
        ("ares/n64/ai/io.cpp", "      io.dmaLength[io.dmaCount] = length;",
         "      " + event(4, "AI", "io.dmaAddress[io.dmaCount], length, io.dmaCount") +
         " extern void cartelloAudioSnapshot(bool,unsigned,unsigned);"
         " cartelloAudioSnapshot(false,io.dmaAddress[io.dmaCount],length);"
         "\n      io.dmaLength[io.dmaCount] = length;"),
        ("ares/n64/ai/io.cpp", "  debugger.io(Write, address, data);",
         "  if(address == 2 || address == 4) " + event(4, "AR", "address, data_, dac.period") +
         "\n  debugger.io(Write, address, data);"),
        ("ares/n64/si/io.cpp", "    cpu.queueInsert(Queue::SI_DMA_Write, 4065*3);",
         "    " + event(16, "SI", "4, 0, 0") + "\n    cpu.queueInsert(Queue::SI_DMA_Write, 4065*3);"),
        ("ares/n64/vi/io.cpp", "  debugger.io(Write, address, data);",
         "  extern void cartelloVertical(unsigned, unsigned);\n  cartelloVertical(address, data);\n"
         "  debugger.io(Write, address, data);"),
        ("ares/n64/mi/mi.cpp", "  case IRQ::VI: irq.vi.line = 1; break;",
         "  case IRQ::VI: { extern void cartelloVertical(unsigned, unsigned); "
         "cartelloVertical(16, vi.io.coincidence); irq.vi.line = 1; break; }"),
        ("ares/n64/si/io.cpp", "    int cycles = pif.estimateTiming();",
         "    extern void cartelloSerial();\n    cartelloSerial();\n    int cycles = pif.estimateTiming();"),
        ("ares/n64/vi/vi.cpp", "      screen->setViewport(0, 0, 1, 1);",
         "      extern void cartelloBlank();\n      cartelloBlank();\n      screen->setViewport(0, 0, 1, 1);"),
        ("ares/n64/pi/io.cpp", "    dmaWrite();",
         "    " + event(65, "PI", "io.pbusAddress, io.writeLength + 1, io.dramAddress") +
         "    extern void cartelloTransfer(unsigned);\n    cartelloTransfer(io.writeLength + 1);\n    dmaWrite();"),
        ("ares/n64/ai/ai.cpp", "    dac.left  = (s16)(data >> 16) / 32768.0;",
         "    extern void cartelloSample(uint32_t, uint32_t);\n    cartelloSample(data, io.dmaAddress[0]);\n"
         "    dac.left  = (s16)(data >> 16) / 32768.0;"),
        ("ares/n64/vi/vi.cpp", "      screen->setViewport(0, 0, width, height);",
         '      extern void cartelloImage(const uint8_t*, unsigned, unsigned);\n'
         '      cartelloImage(rgba, width, height);\n      screen->setViewport(0, 0, width, height);'),
        ("ares/n64/vulkan/vulkan.cpp", "//print(terminal::color::yellow(tag), buffer);",
         'std::fprintf(stderr, "%s", buffer);'),
        ("ares/n64/vi/vi.cpp", "        refreshed = true;\n        screen->frame();",
         "        extern void cartelloField();\n        cartelloField();\n        refreshed = true;\n        screen->frame();"),
        ("ares/n64/controller/gamepad/gamepad.cpp", "    u32 data = read();",
         "    extern uint32_t cartelloPoll();\n    u32 data = cartelloPoll();"),
    ]
    for name, before, after in edits:
        path = src / name
        body = path.read_text()
        if body.count(before) != 1:
            raise ValueError("Unexpected ares instrumentation point: " + name)
        path.write_text(body.replace(before, after))
    build = src / 'CMakeLists.txt'
    body = build.read_text()
    if not body.endswith("return()\n"):
        raise ValueError("Unexpected CMake source")
    build.write_text(body.removesuffix("return()\n") + CMAKE)
    (src / 'comparison.cpp').write_bytes(adapter.read_bytes())


def reference():
    # No user-supplied app or alternative revision.
    receipt = json.loads((LAB / 'receipt.json').read_text())
    name = receipt.get('build')
    if not isinstance(name, str) or not name.startswith('local-') or Path(name).name != name:
        raise ValueError('Invalid ares build ID')
    build = LAB / name
    if ((LAB / 'receipt.json').is_symlink() or any((build / item).resolve() != build / item for item in (EXE, LIB))):
        raise ValueError('Linked ares artifacts')
    if (receipt.get('revision') != REV or receipt.get('adapter') != stamp() or
            receipt.get('renderer') != LIB_HASH or
            receipt.get('binary') != sha((build / EXE).read_bytes()) or sha((build / LIB).read_bytes()) != LIB_HASH):
        raise ValueError('Rebuild the pinned ares adapter')
    return build / EXE, build / LIB, receipt


def build():
    LAB.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(dir=LAB, prefix='local-'))
    src = work / 'source'
    def run(*args):
        subprocess.run(args, check=True, cwd=work)
    run('git', 'clone', '--depth=1', '--branch=v148', '--single-branch',
        'https://github.com/ares-emulator/ares.git', 'source')
    if subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=src, text=True).strip() != REV:
        raise ValueError('Unreviewed ares revision')
    prepare(src, ADAPTER)
    run('cmake', '-S', 'source', '-B', 'native', '-G', 'Xcode', '-DARES_CORES=n64',
        '-DARES_PROFILE_ACCURACY=ON', '-DARES_BUILD_LOCAL=ON', '-DARES_ENABLE_CHD=OFF',
        '-DENABLE_CCACHE=OFF', '-DCMAKE_OSX_ARCHITECTURES=arm64', '-DCMAKE_OSX_DEPLOYMENT_TARGET=27.0')
    if sha((work / LIB).read_bytes()) != LIB_HASH:
        raise ValueError('Unreviewed ares dependency')
    run('cmake', '--build', 'native', '--config', 'Release', '--target', 'cartello-ares', '--parallel', '5')
    data = dict(revision=REV, adapter=stamp(), build=work.name, binary=sha((work / EXE).read_bytes()),
                renderer=LIB_HASH, compiler=subprocess.check_output(['xcrun', 'clang++', '--version'], text=True))
    receipt = work / 'receipt.json'
    receipt.write_text(json.dumps(data, indent=2))
    receipt.replace(LAB / 'receipt.json')
    print('ares N64 reference', reference()[2]['revision'])


if __name__ == '__main__':
    build()
