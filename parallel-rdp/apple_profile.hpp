#pragma once

// Only compiled into the isolated profiling target. All counters are owned by
// the emulation thread. The interval excludes synchronous image readbacks when
// the timing harness runs with CARTELLO_READBACK=0.
#include <mach/mach.h>
#include <sys/resource.h>
#include "apple_trace.hpp"

namespace AppleProfile {
static uint64_t triangles, rectangles, conflict_ns, render_ns, present_ns;
static bool active, trace, timers;
static uint64_t warmup;

static bool start(Vulkan::Device &device) {
  timers = active && getenv("PARALLEL_RDP_BENCH");
  if (!timers)
    return true;
  const auto &limits = device.get_gpu_properties().limits;
  uint32_t count = 0;
  vkGetPhysicalDeviceQueueFamilyProperties(device.get_physical_device(), &count, nullptr);
  std::vector<VkQueueFamilyProperties> families(count);
  vkGetPhysicalDeviceQueueFamilyProperties(device.get_physical_device(), &count, families.data());
  if (!(limits.timestampPeriod > 0) || !limits.timestampComputeAndGraphics)
    return false;
  for (auto index : {Vulkan::QUEUE_INDEX_GRAPHICS, Vulkan::QUEUE_INDEX_COMPUTE}) {
    auto family = device.get_queue_info().family_indices[index];
    if (family >= count || families[family].timestampValidBits != 64)
      return false;
  }
  const char *skip = getenv("CARTELLO_TIMER_SKIP");
  warmup = skip ? strtoull(skip, nullptr, 10) : 0;
  return true;
}

// Only drain at the measurement boundaries in the opt-in diagnostic run.
static void finish(Vulkan::Device &device, uint64_t end) {
  if (!timers || end <= warmup)
    return;
  device.wait_idle();
  device.timestamp_log([&](const std::string &tag, const Vulkan::TimestampIntervalReport &r) {
    fprintf(stderr, "CARTELLO_TIMER_V1 %llu %llu %s %.9g %.9g %.9g\n",
            (unsigned long long)warmup, (unsigned long long)end, tag.c_str(),
            1e6 * r.time_per_accumulation, 1e6 * r.time_per_frame_context,
            r.accumulations_per_frame_context);
  });
}
static unsigned readback_period = 30;

static void sample(Vulkan::Device &device, uint64_t field, uint64_t waits) {
  if (AppleTrace::log)
    os_signpost_event_emit(AppleTrace::log, OS_SIGNPOST_ID_EXCLUSIVE, "VI", "field=%llu",
                           (unsigned long long)field);
  if (timers && field + 1 == warmup) {
    device.wait_idle();
    device.timestamp_log_reset();
  }
  if (trace)
    printf("CARTELLO_V1 COST %llu %llu %llu %llu\n", (unsigned long long)field,
           (unsigned long long)conflict_ns, (unsigned long long)render_ns,
           (unsigned long long)present_ns);
  if (!active || field % 60)
    return;
  if (trace)
    printf("CARTELLO_V1 ALLOC %llu %llu %llu\n", (unsigned long long)field,
           (unsigned long long)AppleTrace::allocations.load(), (unsigned long long)AppleTrace::bytes.load());
  task_vm_info_data_t info = {};
  mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
  if (task_info(mach_task_self(), TASK_VM_INFO, reinterpret_cast<task_info_t>(&info), &count)
      != KERN_SUCCESS)
    return;
  Vulkan::HeapBudget budgets[VK_MAX_MEMORY_HEAPS] = {};
  device.get_memory_budget(budgets);
  uint64_t tracked = 0;
  for (auto &heap : budgets)
    tracked += heap.tracked_usage;
  struct rusage usage = {};
  getrusage(RUSAGE_SELF, &usage);
  uint64_t cpu_us = 1000000ull * (usage.ru_utime.tv_sec + usage.ru_stime.tv_sec)
                  + usage.ru_utime.tv_usec + usage.ru_stime.tv_usec;
  printf("CARTELLO_V1 SAMPLE %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu\n",
         (unsigned long long)field, (unsigned long long)info.phys_footprint,
         (unsigned long long)info.resident_size, (unsigned long long)tracked,
         (unsigned long long)cpu_us, (unsigned long long)triangles,
         (unsigned long long)rectangles, (unsigned long long)waits,
         (unsigned long long)conflict_ns, (unsigned long long)render_ns,
         (unsigned long long)present_ns);
}
} // namespace AppleProfile
