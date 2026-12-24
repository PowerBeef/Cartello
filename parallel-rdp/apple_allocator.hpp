#pragma once

#include "device.hpp"
#include <cstdlib>

// Granite's lean mode keeps up to 4 MiB per block, leaving the top size
// class unused. Give only optimal images a separate reusable 16 MiB class.
// Do not parent small pools to it, which would increase their minimum size.
namespace AppleAllocator {
constexpr uint32_t image_block = 16 * 1024 * 1024;
static_assert(Util::LegionAllocator::NumSubBlocks == 32);

static bool enabled(const Vulkan::Device &device) {
  if (!device.get_context_options().lean_memory_mode ||
      device.get_device_features().driver_id != VK_DRIVER_ID_MESA_KOSMICKRISP)
    return false;
#ifdef CARTELLO_PROFILE
  static const bool baseline = std::getenv("CARTELLO_TEST_DATA") && std::getenv("CARTELLO_PROFILE_DEDICATED");
  if (baseline)
    return false;
#endif
  return true;
}

static void configure(Vulkan::Allocator &allocator, const Vulkan::Device &device) {
  if (!enabled(device))
    return;
  for (auto mode : {Vulkan::AllocationMode::OptimalResource, Vulkan::AllocationMode::OptimalRenderTarget}) {
    auto &pool = allocator.get_class_allocator(Vulkan::MemoryClass::Huge, mode);
    pool.set_sub_block_size(image_block / Util::LegionAllocator::NumSubBlocks);
  }
}

// Only relax Granite's synthetic preference. The driver's own preferences,
// requirements and external-image constraints still take precedence.
static bool pool_image(const Vulkan::Device &device, Vulkan::AllocationMode mode, VkDeviceSize size) {
  return (mode == Vulkan::AllocationMode::OptimalRenderTarget ||
          mode == Vulkan::AllocationMode::OptimalResource) &&
         size <= image_block && enabled(device);
}
} // namespace AppleAllocator
