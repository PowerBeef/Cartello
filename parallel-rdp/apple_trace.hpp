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
