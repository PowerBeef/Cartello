#pragma once

// Only compiled into the isolated profiling target. All counters are owned by
// the emulation thread. The interval excludes synchronous image readbacks when
// the timing harness runs with CARTELLO_READBACK=0.
#include <mach/mach.h>
#include <sys/resource.h>
#include "apple_trace.hpp"

namespace AppleProfile {
static uint64_t triangles, rectangles, conflict_ns, render_ns, present_ns;
static bool active, trace;
static unsigned readback_period = 30;

static void sample(Vulkan::Device &device, uint64_t field, uint64_t waits) {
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
