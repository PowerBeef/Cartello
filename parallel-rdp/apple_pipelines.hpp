#pragma once

#include <initializer_list>

// Included after the staged shader bank. Use the renderer's compilation
// worker, without dispatches, descriptor bindings or access to guest memory.
namespace ApplePipelines {
template <typename Caps, typename Worker>
static void prepare(Vulkan::Device &device, const RDP::ShaderBank &bank,
                    const Caps &caps, uint32_t rdram_size, bool coherent, Worker &worker) {
  const auto &features = device.get_device_features();
  if (caps.force_sync || caps.ubershader || features.driver_id != VK_DRIVER_ID_MESA_KOSMICKRISP)
    return;

  // Derive the same keys as the ordinary dispatches. The original synchronous
  // lookup still handles an early draw, a cache miss or a different format.
  auto cmd = device.request_command_buffer();
  auto enqueue = [&](Vulkan::Program *program, std::initializer_list<uint32_t> values) {
    cmd->set_program(program);
    cmd->set_specialization_constant_mask((1u << values.size()) - 1);
    unsigned index = 0;
    for (uint32_t value : values)
      cmd->set_specialization_constant(index++, value);
    Vulkan::DeferredPipelineCompile pipeline;
    cmd->extract_pipeline_state(pipeline);
    worker.push(std::move(pipeline));
  };

  constexpr uint32_t width = RDP::ImplementationConstants::TileWidth;
  constexpr uint32_t height = RDP::ImplementationConstants::TileHeight;
  constexpr uint32_t workgroup = RDP::ImplementationConstants::DefaultWorkgroupSize;
  constexpr uint32_t primitives = RDP::Limits::MaxPrimitives;
  const uint32_t scale = caps.upscaling;
  const uint32_t subgroup = caps.subgroup_tile_binning ? features.vk11_props.subgroupSize : 32u;
  for (uint32_t factor : {1u, scale}) {
    const uint32_t shift = Util::trailing_zeroes(factor);
    const uint32_t max_width = factor * RDP::Limits::MaxWidth;
    // Generic fallback while the renderer specializes a game's combiner.
    enqueue(bank.rasterizer, {width, height, shift << RDP::RASTERIZATION_UPSCALING_LOG2_BIT_OFFSET});
    enqueue(bank.span_setup, {factor * workgroup, shift});

    if (caps.subgroup_tile_binning) {
      cmd->enable_subgroup_size_control(true);
      cmd->set_subgroup_size_log2(true, 5, Util::trailing_zeroes(subgroup));
    }
    enqueue(bank.tile_binning_combined, {subgroup, width, height, primitives,
                                         max_width, caps.max_num_tile_instances, factor});
    cmd->enable_subgroup_size_control(false);

    // Only the common 16-bit pass with separate depth at native and selected scale.
    const bool write_mask = factor == 1 ? !coherent : caps.super_sample_readback;
    enqueue(bank.depth_blend, {rdram_size, uint32_t(RDP::FBFormat::RGBA5551), 0, width,
                               height, primitives, max_width, uint32_t(write_mask) | (shift << 1u)});
    if (scale == 1)
      break;
  }
  enqueue(bank.clear_indirect_buffer, {workgroup});
  enqueue(bank.tmem_update, {workgroup});
  if (scale > 1) {
    // The upscaler also aliases depth to color on color-only passes.
    for (uint32_t alias : {0u, 1u}) {
      enqueue(bank.update_upscaled_domain_pre, {rdram_size, 1, alias, workgroup, scale * scale});
      enqueue(bank.update_upscaled_domain_post, {rdram_size, 1, alias, workgroup, scale * scale});
    }
  }
  device.submit_discard(cmd);
}
} // namespace ApplePipelines
