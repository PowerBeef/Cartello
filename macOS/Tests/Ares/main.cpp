// Headless v148 frontend. Built only in the isolated ares test tree.
#include <mia/mia.hpp>
#include <n64/n64.hpp>
#include <cstdio>
#include <fstream>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <mutex>

namespace machine = ares::Nintendo64;
static std::vector<uint32_t> inputs;
static unsigned fields = 0;
static unsigned polls = 0;
static std::ofstream surfaces;
// Optional post-VI samples, separate from the pre-filter RDRAM snapshots.
static std::ofstream filtered;
static bool displayTest = false;
static std::atomic<unsigned> producing{0};
static std::atomic<bool> closedWindow{false};
static bool privateBoot = false;
static bool timing = false;
static unsigned transfers = 0, serialReads = 0;
static uint64_t bytes = 0;


// Private, opt-in event counters. No program, saved state or input is
// selected here. The adapter observes synchronization boundaries only.
static unsigned edgeMask = 0, firstCall = 0, lastCall = 0, eventCount = 0;
static uint32_t watch[32];
static unsigned watched = 0;
static std::vector<unsigned> taps;
static bool buckets[1024];
static unsigned long long wordNumber = 0, wordDigest = 0;
static bool configureEdges() {
  const char* spec = std::getenv("CARTELLO_TEST_EDGES");
  if (!spec) return true;
  if (!privateBoot || !timing) return false;
  // Decimal mask and half-open call window followed by optional hexadecimal PCs.
  int n = 0;
  if (std::sscanf(spec, "%u,%u,%u%n", &edgeMask, &firstCall, &lastCall, &n) != 3 ||
      !edgeMask || edgeMask > 127 || firstCall > lastCall || lastCall - firstCall > 16 ||
      lastCall > 108000) return false;
  if (const char* frames = std::getenv("CARTELLO_TEST_TAPS")) {
    if (!(edgeMask & 32)) return false;
    for (;;) {
      unsigned f;
      int used;
      if (std::sscanf(frames, "%u%n", &f, &used) != 1 || f >= 108000 || taps.size() >= 32) return false;
      for (auto prev : taps) if (prev == f) return false;
      taps.push_back(f);
      frames += used;
      if (!*frames) break;
      if (*frames++ != ',') return false;
    }
  }
  spec += n;
  while (*spec) {
    if (watched == 32 || std::sscanf(spec, ",%8x%n", &watch[watched], &n) != 1 ||
        watch[watched] & 3) return false;
    buckets[watch[watched++] >> 2 & 1023] = true;
    spec += n;
  }
  return true;
}

namespace ares::Nintendo64 {
// The interpreter records a fill immediately, but commits the associated
// clocks only at the end of synchronize(). Include pending clocks without
// stepping the CPU. Peripheral callbacks observe the synchronization edge,
// not a reconstructed sub-instruction bus timestamp.
unsigned long long cartelloSynchronizing = 0;
static unsigned long long issued = 0;
void cartelloEdge(unsigned mask, const char* label, unsigned x, unsigned y, unsigned z,
                  bool beforeIssue);
void cartelloEdge(unsigned mask, const char* label, unsigned x, unsigned y, unsigned z) {
  cartelloEdge(mask, label, x, y, z, false);
}
void cartelloEdge(unsigned mask, const char* label, unsigned x, unsigned y, unsigned z,
                  bool beforeIssue) {
  if (!(edgeMask & mask) || fields >= inputs.size()) return;
  if (++eventCount > 500000) std::_Exit(16);
  const auto& p = cpu.profile;
  auto pending = cartelloSynchronizing + (static_cast<unsigned long long>(cpu.clock) >> 1);
  // The fetch has already charged the instruction's one base clock.
  if (beforeIssue && pending) --pending;
  std::printf("E %s %u %llu %llu %llu %llu %llu %llu %llu %u %u %u\n",
    label, fields, (unsigned long long)p.cpuCycles + pending, (unsigned long long)cpu.scc.count + pending,
    issued,
    (unsigned long long)p.dcacheHits, (unsigned long long)p.dcacheMisses,
    (unsigned long long)p.dcacheWritebacks, (unsigned long long)p.icacheMisses, x, y, z);
}
// Opt-in snapshots bypass the RBus. Never read or advance the emulated
// bus, drain a device queue or expose the contents of guest memory.
static bool audioTask;
static uint32_t taskBytes;
static uint64_t taskHash;
void cartelloAudioSnapshot(bool launch, unsigned address, unsigned size) {
  if (!(edgeMask & 4)) return;
  const auto label = launch ? "ACMD" : "AQUEUE";
  if (((address | size) & 3) || size > 0x40000 || uint64_t(address)+size > rdram.ram.size) {
    cartelloEdge(4,label,~0u,0,0);
    return;
  }
  uint64_t digest=0;
  auto& memory=static_cast<Memory::Writable&>(rdram.ram);
  for (unsigned i=0;i<size;i+=4)
    digest=digest*1099511628211ULL ^ uint32_t(memory.read<Word>(address+i));
  cartelloEdge(4,label,size,digest>>32,digest);
}
void cartelloTask(bool audio, unsigned address, unsigned size) {
  audioTask=audio && (edgeMask & 6)==6;
  taskHash=taskBytes=0;
  if (audioTask) cartelloAudioSnapshot(true,address,size);
}
void cartelloTaskWrite(unsigned address, unsigned low, unsigned high) {
  if (!audioTask) return;
  for (uint32_t word : {low,high}) {
    taskHash=((taskHash*1099511628211ULL)^(address&0xfffffc))*1099511628211ULL ^ word;
    taskBytes+=4;
    address+=4;
  }
}
void cartelloTaskEnd() {
  if (audioTask) cartelloEdge(4,"ASPW",taskBytes,taskHash>>32,taskHash);
  audioTask=false;
}

void cartelloInstruction(unsigned pc, unsigned instruction) {
  if (!edgeMask) return;
  if (watched && buckets[pc >> 2 & 1023]) {
    for (unsigned i = 0; i < watched; i++) if (watch[i] == pc) {
      cartelloEdge(1, "WATCH", pc, cpu.ipu.r[31].u32, cpu.ipu.r[29].u32, true);
      break;
    }
  }
  if (fields >= firstCall && fields < lastCall && (instruction >> 26) == 3) {
    cartelloEdge(1, "CALL", pc, ((pc+4) & 0xf0000000) | ((instruction & 0x03ffffff) << 2),
                 cpu.ipu.r[31].u32, true);
  }
  ++issued;
}

// VI::refresh runs between mapScanoutRead and endScanout. ares prevents the
// next scanout from replacing this buffer until that handoff completes.
void cartelloBlank() {
  // Only the renderer's explicit no-surface path with a disabled
  // horizontal window can stand in for a scheduled private scanout.
  auto index = producing.load();
  if (privateBoot && index % 30 == 0 && closedWindow.load())
    std::printf("B %u\n", index);
}
void cartelloVertical(unsigned reg, unsigned value) {
  if (reg < 14) cartelloEdge(8, "VI", reg, value, 0);
  if (!timing || fields >= 4 || (reg > 7 && reg != 16) || reg == 1) return;
  std::printf("I %u %u %u %llu %u %lld\n", fields, reg, value,
    static_cast<unsigned long long>(cpu.scc.count), unsigned(vi.io.vcounter),
    static_cast<long long>(vi.clock));
}
void cartelloSerial() {
  cartelloEdge(16, "SI", 1, 0, 0);
  if (timing && ++serialReads <= 128)
    std::printf("S %u %u %llu\n", fields, serialReads, static_cast<unsigned long long>(cpu.scc.count));
}
void cartelloTransfer(unsigned length) {
  ++transfers;
  bytes += length;
}
void cartelloImage(const uint8_t* rgba, unsigned w, unsigned h) {
  auto index = producing.load();
  if (w < 8 || h < 6 || w > 640 || h > 576) return;
  // Full-display probes preserve every field. The public event trace
  // continues to use its regular sampling interval.
  if (privateBoot && (edgeMask & 32)) {
    // Post-filter callback may run on the graphics thread. Tag its producer,
    // without touching the CPU profile or its mutable event count.
    for (auto f : taps) if (f == index) {
      char file[32];
      std::snprintf(file, sizeof(file), "field-%u.rgba", f);
      auto out = std::fopen(file, "wbx");
      if (!out || std::fwrite(rgba, 4, size_t(w)*h, out) != size_t(w)*h || std::fclose(out)) std::_Exit(15);
    }
    uint64_t digest = 0;
    for (size_t i = 0; i < size_t(w)*h; ++i)
      for (unsigned c = 0; c < 3; ++c) digest = digest * 1099511628211ULL ^ rgba[i*4+c];
    std::printf("IMAGE %u %u %u %016llx\n",index,w,h,(unsigned long long)digest);
  }
  if (index % 30 && !displayTest) return;
  if (filtered.is_open()) {
    const uint32_t header[] = {index, w, h};
    filtered.write(reinterpret_cast<const char*>(header), sizeof(header));
    filtered.write(reinterpret_cast<const char*>(rgba), size_t(w)*h*4);
    if (!filtered) std::_Exit(15);
  }
  if (index % 30) return;
  char text[289] = {};
  unsigned offset = 0;
  for (unsigned row = 0; row < 6; row++) for (unsigned col = 0; col < 8; col++) {
    unsigned x0 = w*col/8, x1 = w*(col+1)/8, y0 = h*row/6, y1 = h*(row+1)/6;
    uint64_t sums[3] = {};
    for(unsigned y = y0; y < y1; y++) for(unsigned x = x0; x < x1; x++)
      for (unsigned c = 0; c < 3; c++) sums[c] += rgba[(y*w+x)*4+c];
    for(auto sum : sums) {
      std::snprintf(text + offset, 3, "%02x", unsigned(sum / ((x1-x0)*(y1-y0))));
      offset += 2;
    }
  }
  std::printf("R %u %s\n", index, text);
}
uint32_t cartelloPoll() {
  if (fields >= inputs.size() || ++polls > 1000000) std::_Exit(13);
  if (timing && polls <= 16)
    std::printf("J %u %u %llu\n", fields, polls, static_cast<unsigned long long>(cpu.scc.count));
  cartelloEdge(16, "POLL", polls, 0, 0);
  auto bytes = inputs[fields];
  std::printf("P %u %u %08x\n", fields, polls, bytes);
  return __builtin_bswap32(bytes);
}
// Per-field checksum over active AI data words, before host resampling.
static uint64_t audio = 0;
static unsigned samples = 0;
static uint64_t addressDigest = 0;
static unsigned onsetWords = 0;
static uint64_t onsetDigest = 0;
void cartelloSample(uint32_t pair, uint32_t address) {
  audio = audio * 1099511628211ULL ^ pair;
  ++samples;
  if (edgeMask & 4) {
    // A second observation starts at the first nonzero stereo word.
    // Preserve the absolute cursor and all leading zeros separately.
    if (pair || onsetWords) {
      if (!onsetWords) cartelloEdge(4, "ONSET", wordNumber, address, 0);
      onsetDigest = onsetDigest * 1099511628211ULL ^ pair;
      if ((++onsetWords & 255) == 0) {
        cartelloEdge(4, "ACTIVE", onsetWords, onsetDigest >> 32, onsetDigest);
        onsetDigest = 0;
      }
    }
    addressDigest = addressDigest * 1099511628211ULL ^ address;
    wordDigest = wordDigest * 1099511628211ULL ^ pair;
    if ((++wordNumber & 255) == 0) {
      cartelloEdge(4, "PCM", wordNumber, wordDigest >> 32, wordDigest);
      cartelloEdge(4, "ADDR", wordNumber, addressDigest >> 32, addressDigest);
      addressDigest = wordDigest = 0;
    }
  }
}
// Raw command stream through the existing FullSync barrier. If a command
// has arrived since the barrier, skip the source tap. Never wait for work
// or force submission to get an extra measurement.
static uint64_t commands = 0;
static unsigned commandWords = 0;
// Group adjacent primitives by their active color image. A descriptor
// alone does not draw. Do not infer writes from clipping or visibility.
struct ColorRun { unsigned address, layout, primitives; };
static std::vector<ColorRun> colorRuns;
static unsigned colorAddress = ~0u, colorLayout = 0, primitives = 0;
void cartelloPacket(const u32* data, unsigned length) {
  if (!(edgeMask & 32)) return;
  for (unsigned i = 0; i < length; ++i) commands = commands * 1099511628211ULL ^ data[i];
  commandWords += length;
  const unsigned op = (unsigned(data[0]) >> 24) & 63;
  if (op == 63) {
    colorAddress = unsigned(data[1]) & 0xffffff;
    colorLayout = unsigned(data[0]) & 0xf803ff;
  }
  if ((op >= 8 && op <= 15) || op == 36 || op == 37 || op == 54) {
    if (colorRuns.empty() || colorRuns.back().address != colorAddress
        || colorRuns.back().layout != colorLayout) {
      if (colorRuns.size() >= 131072) std::_Exit(16);
      colorRuns.push_back({colorAddress, colorLayout, 0});
    }
    ++colorRuns.back().primitives;
    ++primitives;
  }
}
void cartelloSynced() {
  if (!(edgeMask & 32)) return;
  cartelloEdge(32, "TARGETS", colorRuns.size(), primitives, commandWords);
  for (auto run : colorRuns)
    cartelloEdge(32, "TARGET", run.address, run.layout, run.primitives);
  primitives = 0;
  colorRuns.clear();
  cartelloEdge(32, "SYNC", commandWords, commands >> 32, commands);
  commandWords = commands = 0;
}
void cartelloField() {
  if (fields >= inputs.size()) std::_Exit(13);
  cartelloEdge(127, "FIELD", vi.io.dramAddress, vi.io.width, vi.io.colorDepth);
  if (edgeMask & 4) cartelloEdge(4, "TAIL", wordNumber, wordDigest >> 32, wordDigest);
  if (edgeMask & 32) {
    unsigned control = unsigned(vi.io.colorDepth) | unsigned(vi.io.gammaDither) << 2
      | unsigned(vi.io.gamma) << 3 | unsigned(vi.io.divot) << 4 | unsigned(vi.io.serrate) << 6
      | unsigned(vi.io.antialias) << 8;
    cartelloEdge(32, "MODE", control, unsigned(vi.io.xsubpixel) << 16 | unsigned(vi.io.xscale),
      unsigned(vi.io.ysubpixel) << 16 | unsigned(vi.io.yscale));
    cartelloEdge(32, "AREA", unsigned(vi.io.hstart) << 16 | unsigned(vi.io.hend),
      unsigned(vi.io.vstart) << 16 | unsigned(vi.io.vend),
      unsigned(vi.io.halfLinesPerField) << 1 | unsigned(vi.io.field));
  }
  if ((edgeMask & 32) && !commandWords) {
    unsigned origin = vi.io.dramAddress, width = vi.io.width, size = vi.io.colorDepth;
    // Compare memory at the field boundary, including the vertical
    // support rows, with no debugger or memory-controller callbacks.
    const int stride = int(width) * (size == 2 ? 2 : 4);
    auto observe = [&](const char* tag, int start, int length) {
      if (!width || width > 1024 || size < 2 || start < 0 || (start & 3) || (length & 3)
          || unsigned(start+length) > rdram.ram.size) return;
      uint64_t h = 0;
      auto& memory = static_cast<Memory::Writable&>(rdram.ram);
      for (int i = 0; i < length; i += 4)
        h = h * 1099511628211ULL ^ uint32_t(memory.read<Word>(start+i));
      cartelloEdge(32, tag, length, h >> 32, h);
    };
    observe("WINDOW", origin, stride*240);
    const bool pal = vi.io.halfLinesPerField >= 600;
    const int top = (int(vi.io.vstart) - (pal ? 45 : 35)) >> 1;
    const int bottom = (int(vi.io.vend) - (pal ? 45 : 35)) >> 1;
    const int first = top > 0 ? top : 0;
    const int stop = bottom < (pal ? 288 : 240) ? bottom : (pal ? 288 : 240);
    auto row = [&](int y) { return ((y-top)*int(vi.io.yscale)+int(vi.io.ysubpixel)) >> 10; };
    if (stop > first && vi.io.hstart != vi.io.hend)
      observe("SUPPORT", int(origin)+(row(first)-1)*stride, (row(stop-1)-row(first)+4)*stride);
  }
  closedWindow.store(vi.io.hstart == vi.io.hend);
  producing.store(fields);
  if (timing)
    std::printf("T %u %llu %u %llu %u %u %u %u %u %u %u %lld %lld %lld %lld %lld\n", fields,
      static_cast<unsigned long long>(cpu.scc.count), transfers, static_cast<unsigned long long>(bytes),
      unsigned(vi.io.hstart), unsigned(vi.io.hend), unsigned(vi.io.halfLinesPerField),
      unsigned(vi.io.quarterLineDuration), unsigned(vi.io.field), unsigned(vi.io.leapCounter),
      unsigned(ai.dac.period), static_cast<long long>(vi.clock), static_cast<long long>(ai.clock),
      static_cast<long long>(cpu.profile.icacheHits + cpu.profile.icacheMisses),
      static_cast<long long>(cpu.profile.dcacheHits), static_cast<long long>(cpu.profile.dcacheMisses));
  // Optional packed source capture for full-sync synthetic tests.
  // Keep it distinct from the actual post-filter VI output above.
  if (surfaces.is_open()) {
    if (fields >= 90) std::_Exit(14);
    unsigned origin = vi.io.dramAddress;
    unsigned size = vi.io.colorDepth;
    unsigned bytes = 320*240*(size == 2 ? 2 : 4);
    if (vi.io.width != 320 || (vi.io.serrate && !displayTest) || (size != 2 && size != 3) ||
        (origin & 3) || origin + bytes > rdram.ram.size) std::_Exit(14);
    for (unsigned i=0; i<bytes; i+=4) {
      uint32_t word = rdram.ram.read<Word>(origin+i, RBusDevice::VI_DMA);
      surfaces.write(reinterpret_cast<const char*>(&word), sizeof(word));
    }
    if (!surfaces) std::_Exit(15);
  }
  std::printf("V %u %u %u %u %u %u %016llx\n", fields++, unsigned(vi.io.dramAddress),
              unsigned(vi.io.width), unsigned(vi.io.colorDepth), unsigned(vi.io.serrate),
              samples, static_cast<unsigned long long>(audio));
  audio = samples = 0;
}
}

struct Capture : ares::Platform {
  std::shared_ptr<mia::Pak> console = mia::System::create("Nintendo 64");
  std::shared_ptr<mia::Pak> game = mia::Medium::create("Nintendo 64");
  std::shared_ptr<vfs::directory> pad = std::make_shared<vfs::directory>();
  std::atomic<unsigned> lit{0};
  // In the optional per-field RGB probe, do not run the next guest
  // field while the GPU can still be reading the prior field's RDRAM.
  // This is a host frontend barrier. It never advances an emulated clock.
  std::mutex videoMutex;
  std::condition_variable ready;
  unsigned delivered = 0;
  bool received(unsigned expected) {
    std::unique_lock lock{videoMutex};
    return ready.wait_for(lock, std::chrono::seconds{10},
                          [&] { return delivered >= expected; }) && delivered == expected;
  }
  auto pak(ares::Node::Object n) -> std::shared_ptr<vfs::directory> override {
    if (n->name() == "Nintendo 64") return console->pak;
    if (n->name() == "Nintendo 64 Cartridge") return game->pak;
    if (n->name() == "Gamepad") return pad;
    return {};
  }
  auto video(ares::Node::Video::Screen, const u32* pixels, u32 pitch, u32 width, u32 height) -> void override {
    if (edgeMask & 32) {
      std::lock_guard lock{videoMutex};
      ++delivered;
      ready.notify_one();
    }
    if (width < 8 || height < 8 || width > 640 || height > 576) return;
    for (unsigned y = 0; y < height; ++y)
      for (unsigned x = 0; x < width; ++x)
        if (pixels[y * (pitch/4) + x] & 0xffffff) { ++lit; return; }
  }
  auto status(string_view message) -> void override { std::fprintf(stderr, "%s\n", string{message}.data()); }
};

int main(int argc, char** argv) {
  privateBoot = std::getenv("CARTELLO_TEST_GAME_PROBE") != nullptr;
  timing = std::getenv("CARTELLO_TEST_TIMING") != nullptr;
  if (!configureEdges()) return 16;
  displayTest = argc == 5 && std::string(argv[4]) == "--display";
  if (displayTest || (argc == 5 && std::string(argv[4]) == "--surface")) {
    surfaces.open("surface.bin", std::ios::binary);
    if (!surfaces) return 15;
    filtered.open("filtered.bin", std::ios::binary);
    if (!filtered) return 15;
  } else if (argc != 4) return 2;
  std::ifstream script(argv[2], std::ios::binary);
  uint32_t word;
  while(script.read(reinterpret_cast<char*>(&word), 4)) inputs.push_back(word);
  if(!script.eof() || script.gcount() || inputs.size() < 2 || inputs.size() > 108000) return 3;
  bool expanded = std::string(argv[3]) == "8";
  if(!expanded && std::string(argv[3]) != "4") return 4;
  Capture capture;
  ares::platform = &capture;
  capture.pad->append("save.pak", 32768);
  const bool seeded = std::getenv("CARTELLO_TEST_PAK") != nullptr;
  if (seeded) {
    if (!privateBoot) return 17;
    std::ifstream pak("port1.mpk", std::ios::binary);
    std::vector<uint8_t> data(32768);
    if (!pak.read(reinterpret_cast<char*>(data.data()), data.size()) || pak.peek() != EOF ||
        data[0x3a] != 1) return 17;
    auto file = capture.pad->write("save.pak");
    if (!file || file->size() != data.size()) return 17;
    file->write(data.data(), data.size());
    file->setAttribute("loaded", true);
  }
  if (!capture.console || !capture.game || capture.console->load() != successful ||
      capture.game->load(argv[1]) != successful) return 5;
  auto region = capture.game->pak->attribute("region");
  // The upstream media reader exposes header byte zero as an ordered
  // set of supported regions. Choose its first (NTSC) preference, as
  // the native cold boot does. Leave the image and core options intact.
  if (region == "NTSC,PAL,MPAL") region = "NTSC";
  if(region != "NTSC" && region != "PAL") return 6;
  machine::option("Quality", "SD");
  machine::option("Supersampling", "false");
  machine::option("Enable GPU acceleration", "true");
  machine::option("Disable Video Interface Processing", "false");
  machine::option("Weave Deinterlacing", "false");
  machine::option("Homebrew Mode", "false");
  machine::option("Recompiler", "false");
  machine::option("Expansion Pak", expanded ? "true" : "false");
  machine::option("Controller Pak Banks", "32KiB (Default)");
  ares::Node::System root;
  if(!machine::load(root, {"[Nintendo] Nintendo 64 (", region, ")"})) return 7;
  struct Lifetime {
    ares::Node::System& node;
    ~Lifetime() { if(node) node->unload(); }
  } lifetime{root};
  auto slot = root->find<ares::Node::Port>("Cartridge Slot");
  auto port = root->find<ares::Node::Port>("Controller Port 1");
  if(!slot || !port) return 8;
  slot->allocate();
  slot->connect();
  auto controller = port->allocate("Gamepad");
  port->connect();
  auto accessory = controller->find<ares::Node::Port>("Pak");
  if(!accessory) return 9;
  accessory->allocate("Controller Pak");
  accessory->connect();
  root->power();
  unsigned idle = 0;
  while(fields < inputs.size()) {
    auto prior = fields;
    root->run();
    if ((edgeMask & 32) && fields != prior && !capture.received(fields)) return 18;
    if (!machine::vulkan.enable || !machine::vulkan.implementation || machine::vulkan.crashed() ||
        machine::vulkan.disableVideoInterfaceProcessing || machine::vulkan.internalUpscale != 1 ||
        machine::vulkan.supersampleScanout || machine::vulkan.weaveDeinterlacing ||
        machine::cpu.recompiler.enabled || machine::rsp.recompiler.enabled ||
        machine::system.homebrewMode || machine::system.expansionPak != expanded) return 10;
    idle = (prior == fields) ? idle + 1 : 0;
    if(idle > 400) return 11;
  }
  root->unload();
  root.reset();
  if (seeded) {
    // System::unload flushed the virtual Controller Pak. Keep this copy
    // distinct from the unmodified seed and only in the temporary run.
    auto file = capture.pad->read("save.pak");
    std::vector<uint8_t> bytes(32768);
    if (!file || file->size() != bytes.size()) return 17;
    file->read(bytes.data(), bytes.size());
    auto out = std::fopen("port1-after.mpk", "wbx");
    if (!out || std::fwrite(bytes.data(), 1, bytes.size(), out) != bytes.size() ||
        std::fclose(out)) return 17;
  }
  if (surfaces.is_open()) {
    filtered.close();
    if (!filtered) return 15;
    surfaces.close();
    if (!surfaces) return 15;
  }
  if (!capture.lit) return 12;
  std::printf("OK %u %u %s %s %u\n", fields, polls, region.data(), argv[3], capture.lit.load());
  return 0;
}
