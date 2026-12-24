#pragma once
#include <atomic>
#include <os/signpost.h>

// Optional slow-call trace for the profiling player. The single local WSI
// owns this table. Install once before handing it to the device or any workers.
namespace AppleTrace {
static os_log_t log;
struct Scope {
  const char *label;
  os_signpost_id_t id = OS_SIGNPOST_ID_INVALID;
  explicit Scope(const char *stage, uint64_t field = UINT64_MAX) : label(stage) {
    if (log && os_signpost_enabled(log)) {
      id = os_signpost_id_generate(log);
      os_signpost_interval_begin(log, id, "Player", "%{public}s field=%llu",
                                 stage, (unsigned long long)field);
    }
  }
  ~Scope() {
    if (id != OS_SIGNPOST_ID_INVALID)
      os_signpost_interval_end(log, id, "Player", "%{public}s", label);
  }
};

struct Timer {
  const char *name;
  Scope scope{name};
  uint64_t start = SDL_GetTicksNS();
  ~Timer() {
    auto end = SDL_GetTicksNS();
    if (end - start >= 2000000)
      printf("CARTELLO_V1 CALL %s %llu %llu\n", name,
             (unsigned long long)start, (unsigned long long)end);
  }
};

template <auto Member, typename R, typename... Args>
static void observe(VolkDeviceTable &table, R (*VolkDeviceTable::*member)(Args...), const char *name) {
  static auto original = table.*member;
  static auto label = name;
  if (original)
    table.*Member = [](Args... args) -> R {
      Timer timer{label};
      return original(args...);
    };
}

static std::atomic<uint64_t> allocations, bytes;
static void install(Vulkan::Context &context) {
  // Granite exposes its non-const Context's dispatch table via a read-only accessor.
  auto &table = const_cast<VolkDeviceTable &>(context.get_device_table());
#define CARTELLO_OBSERVE(method) observe<&VolkDeviceTable::method>(table, &VolkDeviceTable::method, #method)
  static auto allocate = table.vkAllocateMemory;
  table.vkAllocateMemory = [](VkDevice dev, const VkMemoryAllocateInfo *info,
                              const VkAllocationCallbacks *callbacks, VkDeviceMemory *out) {
    Timer timer{"vkAllocateMemory"};
    allocations.fetch_add(1, std::memory_order_relaxed);
    bytes.fetch_add(info->allocationSize, std::memory_order_relaxed);
    return allocate(dev, info, callbacks, out);
  };
  CARTELLO_OBSERVE(vkFreeMemory);
  CARTELLO_OBSERVE(vkCreateImage);
  CARTELLO_OBSERVE(vkBindImageMemory);
  CARTELLO_OBSERVE(vkCreateComputePipelines);
  CARTELLO_OBSERVE(vkCreateGraphicsPipelines);
  CARTELLO_OBSERVE(vkQueueSubmit);
  CARTELLO_OBSERVE(vkQueueSubmit2);
  CARTELLO_OBSERVE(vkQueuePresentKHR);
  CARTELLO_OBSERVE(vkAcquireNextImageKHR);
  CARTELLO_OBSERVE(vkWaitForFences);
  CARTELLO_OBSERVE(vkWaitSemaphores);
  CARTELLO_OBSERVE(vkDeviceWaitIdle);
  CARTELLO_OBSERVE(vkQueueWaitIdle);
#undef CARTELLO_OBSERVE
}
} // namespace AppleTrace
