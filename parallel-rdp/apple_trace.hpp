#pragma once
#include <atomic>

// Optional slow-call trace for the profiling player. The single local WSI
// owns this table. Install once before handing it to the device or any workers.
namespace AppleTrace {
struct Timer {
  const char *name;
  uint64_t start = SDL_GetTicksNS();
  ~Timer() {
    auto end = SDL_GetTicksNS();
    if (end - start >= 2000000)
      printf("G64_V1 CALL %s %llu %llu\n", name,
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
#define G64_OBSERVE(method) observe<&VolkDeviceTable::method>(table, &VolkDeviceTable::method, #method)
  static auto allocate = table.vkAllocateMemory;
  table.vkAllocateMemory = [](VkDevice dev, const VkMemoryAllocateInfo *info,
                              const VkAllocationCallbacks *callbacks, VkDeviceMemory *out) {
    Timer timer{"vkAllocateMemory"};
    allocations.fetch_add(1, std::memory_order_relaxed);
    bytes.fetch_add(info->allocationSize, std::memory_order_relaxed);
    return allocate(dev, info, callbacks, out);
  };
  G64_OBSERVE(vkFreeMemory);
  G64_OBSERVE(vkCreateImage);
  G64_OBSERVE(vkBindImageMemory);
  G64_OBSERVE(vkCreateComputePipelines);
  G64_OBSERVE(vkCreateGraphicsPipelines);
  G64_OBSERVE(vkQueueSubmit);
  G64_OBSERVE(vkQueueSubmit2);
  G64_OBSERVE(vkQueuePresentKHR);
  G64_OBSERVE(vkAcquireNextImageKHR);
  G64_OBSERVE(vkWaitForFences);
  G64_OBSERVE(vkWaitSemaphores);
  G64_OBSERVE(vkDeviceWaitIdle);
  G64_OBSERVE(vkQueueWaitIdle);
#undef G64_OBSERVE
}
} // namespace AppleTrace
