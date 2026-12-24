#pragma once
// Opt-in correctness test. Hash the same VI image and final attachment that
// the player presents. Never write user frames or stall normal gameplay.
namespace AppleReadback {
using namespace Vulkan;
struct Sample {
  BufferHandle buffer;
  unsigned width, height;
  VkFormat format;
};

static Sample capture(Device &device, CommandBuffer &cmd, const Image &image,
                      VkImageLayout layout) {
  Sample sample = {{}, image.get_width(), image.get_height(), image.get_format()};
  if (!(image.get_create_info().usage & VK_IMAGE_USAGE_TRANSFER_SRC_BIT))
    return sample;
  switch (sample.format) {
  case VK_FORMAT_R8G8B8A8_UNORM:
  case VK_FORMAT_R8G8B8A8_SRGB:
  case VK_FORMAT_B8G8R8A8_UNORM:
  case VK_FORMAT_B8G8R8A8_SRGB:
  case VK_FORMAT_A2B10G10R10_UNORM_PACK32:
  case VK_FORMAT_A2R10G10B10_UNORM_PACK32:
    break;
  default:
    return sample;
  }
  BufferCreateInfo info = {};
  info.size = size_t(sample.width) * sample.height * 4;
  info.usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT;
  info.domain = BufferDomain::CachedHost;
  sample.buffer = device.create_buffer(info);
  if (!sample.buffer)
    return sample;
  cmd.image_barrier(image, layout, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
                    VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT,
                    VK_ACCESS_2_MEMORY_READ_BIT | VK_ACCESS_2_MEMORY_WRITE_BIT,
                    VK_PIPELINE_STAGE_2_COPY_BIT, VK_ACCESS_2_TRANSFER_READ_BIT);
  cmd.copy_image_to_buffer(*sample.buffer, image, 0, {}, {sample.width, sample.height, 1},
                           0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1});
  cmd.image_barrier(image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, layout,
                    VK_PIPELINE_STAGE_2_COPY_BIT, VK_ACCESS_2_TRANSFER_READ_BIT,
                    VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT, VK_ACCESS_2_MEMORY_READ_BIT);
  return sample;
}

#ifdef CARTELLO_PROFILE
// Diagnostic only. Compare regional means with a separately captured
// console signal without exporting player images. Accept RGBA8 VI only.
static void report_regions(const uint32_t *pixels, const Sample &sample, uint64_t field) {
  if (sample.format != VK_FORMAT_R8G8B8A8_UNORM || sample.width < 8 || sample.height < 6)
    return;
  char result[8 * 6 * 6 + 1];
  char *out = result;
  constexpr char hex[] = "0123456789abcdef";
  for (unsigned row = 0; row < 6; ++row) {
    unsigned top = row * sample.height / 6, bottom = (row + 1) * sample.height / 6;
    for (unsigned col = 0; col < 8; ++col) {
      unsigned left = col * sample.width / 8, right = (col + 1) * sample.width / 8;
      uint64_t sum[3] = {};
      for (unsigned y = top; y < bottom; ++y)
        for (unsigned x = left; x < right; ++x) {
          uint32_t rgba = pixels[y * sample.width + x];
          for (unsigned i = 0; i < 3; ++i)
            sum[i] += (rgba >> (8 * i)) & 255;
        }
      for (auto total : sum) {
        unsigned mean = unsigned(total / ((right - left) * (bottom - top)));
        *out++ = hex[mean >> 4];
        *out++ = hex[mean & 15];
      }
    }
  }
  *out = 0;
  printf("CARTELLO_V1 REGIONS %llu %s\n", (unsigned long long)field, result);
}
#endif

static void report(Device &device, const char *label, const Sample &sample, uint64_t field) {
  if (!sample.buffer)
    return;
  auto *data = static_cast<const uint32_t *>(device.map_host_buffer(*sample.buffer, MEMORY_ACCESS_READ_BIT));
  if (!data)
    return;
  size_t count = size_t(sample.width) * sample.height;
  bool packed = sample.format == VK_FORMAT_A2B10G10R10_UNORM_PACK32 ||
                sample.format == VK_FORMAT_A2R10G10B10_UNORM_PACK32;
  uint32_t mask = packed ? 0x3fffffff : 0xffffff;
  size_t lit = 0;
  for (size_t i = 0; i < count; ++i)
    lit += (data[i] & mask) != 0;
  Util::Hasher hash;
  hash.data(data, count * 4);
#ifdef CARTELLO_PROFILE
  if (strcmp(label, "vi") == 0 && getenv("CARTELLO_TEST_DATA") &&
      SDL_GetHintBoolean("CARTELLO_PROFILE_REGIONS", false))
    report_regions(data, sample, field);
#endif
  device.unmap_host_buffer(*sample.buffer, MEMORY_ACCESS_READ_BIT);
  printf("CARTELLO_V1 IMAGE %s %llu %ux%u %u %zu %016llx\n", label,
         (unsigned long long)field, sample.width, sample.height,
         unsigned(sample.format), lit, (unsigned long long)hash.get());
  fflush(stdout);
}

static void submit(Device &device, CommandBufferHandle &cmd, const Image &vi, uint64_t field) {
  const auto &target = device.get_swapchain_view().get_image();
  auto source = capture(device, *cmd, vi, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL);
  auto final = capture(device, *cmd, target, target.get_swapchain_layout());
  cmd->barrier(VK_PIPELINE_STAGE_2_COPY_BIT, VK_ACCESS_2_TRANSFER_READ_BIT | VK_ACCESS_2_TRANSFER_WRITE_BIT,
               VK_PIPELINE_STAGE_2_HOST_BIT, VK_ACCESS_2_HOST_READ_BIT);
  Fence fence;
  device.submit(cmd, &fence);
  fence->wait();
  report(device, "vi", source, field);
  report(device, "final", final, field);
}
} // namespace AppleReadback
