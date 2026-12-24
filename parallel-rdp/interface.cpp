#include "interface.hpp"
#ifdef CARTELLO_ACHIEVEMENTS
#include "../retroachievements/retroachievements.h"
#endif
#include "rdp_device.hpp"
#include "rdram_tracker.hpp"
#include "spirv.hpp"
#include "spirv_crt.hpp"
#include "wsi.hpp"
#include "wsi_platform.hpp"
#include <SDL3/SDL_vulkan.h>
#include <SDL3_ttf/SDL_ttf.h>
#include <cmath>
#include <map>
#include <fstream>
#include <mach-o/dyld.h>
#include <filesystem>
#include "apple_readback.hpp"
#ifdef CARTELLO_PROFILE
#include "apple_profile.hpp"
#endif
#include <unistd.h>


using namespace Vulkan;

#define DP_STATUS_XBUS_DMA 0x01
#define DP_STATUS_FREEZE 0x02
#define DP_STATUS_FLUSH 0x04
#define DP_STATUS_START_GCLK 0x008
#define DP_STATUS_TMEM_BUSY 0x010
#define DP_STATUS_PIPE_BUSY 0x020
#define DP_STATUS_CMD_BUSY 0x040
#define DP_STATUS_CBUF_READY 0x080
#define DP_STATUS_DMA_BUSY 0x100
#define DP_STATUS_END_VALID 0x200
#define DP_STATUS_START_VALID 0x400

enum dpc_registers {
  DPC_START_REG,
  DPC_END_REG,
  DPC_CURRENT_REG,
  DPC_STATUS_REG,
  DPC_CLOCK_REG,
  DPC_BUFBUSY_REG,
  DPC_PIPEBUSY_REG,
  DPC_TMEM_REG,
  DPC_REGS_COUNT
};

enum vi_registers {
  VI_STATUS_REG,
  VI_ORIGIN_REG,
  VI_WIDTH_REG,
  VI_V_INTR_REG,
  VI_CURRENT_REG,
  VI_BURST_REG,
  VI_V_SYNC_REG,
  VI_H_SYNC_REG,
  VI_LEAP_REG,
  VI_H_START_REG,
  VI_V_START_REG,
  VI_V_BURST_REG,
  VI_X_SCALE_REG,
  VI_Y_SCALE_REG,
  VI_REGS_COUNT
};

enum user_event_codes {
  USER_EVENT_SAVE_STATE = 1,
  USER_EVENT_LOAD_STATE = 2,
  USER_EVENT_EXIT_GAME = 3,
  USER_EVENT_FAST_FORWARD = 4,
  USER_EVENT_LOAD_REWIND = 5,
  USER_EVENT_PAUSE = 6,
  USER_EVENT_FPS = 7,
  USER_EVENT_PREVIOUS_SLOT = 10,
  USER_EVENT_NEXT_SLOT = 11,
};

typedef struct {
  uint32_t depthbuffer_address;
  uint32_t framebuffer_address;
  uint32_t framebuffer_pixel_size;
  uint32_t framebuffer_width;
  uint32_t texture_pixel_size;
  bool depth_compare;
  bool depth_update;
} FrameBufferInfo;

typedef struct {
  uint32_t cmd_data[0x00040000 >> 2];
  int cmd_cur;
  int cmd_ptr;
  int32_t scissor_xh, scissor_yh, scissor_xl, scissor_yl;
  // Last pixel column/row for the exclusive scissor edges.
  int32_t scissor_x_last, scissor_y_last;
  uint32_t scissor_field;    // interlace: only every other line is drawn
  uint32_t scissor_keep_odd; // which lines are kept in field mode
  uint32_t cycle_type;
  uint64_t busy_until; // CPU cycle at which the RDP finishes its queued work
  FrameBufferInfo frame_buffer_info;
} RDP_DEVICE;

static void *g_tmem = nullptr;
static void *g_hidden_rdram = nullptr;

typedef struct {
  uint32_t fps;
  uint32_t vis;
} FPS_DATA;

typedef struct {
  std::string message;
  uint64_t milliseconds;
  Vulkan::ImageHandle image;
} Message;

static SDL_Window *window;
static RDP::CommandProcessor *processor;
static SDL_WSIPlatform *wsi_platform;
static WSI *wsi;
static bool watching, graphics_ready, first_present, valid_scanout;
static uint64_t rdram_waits;
static bool readback, diagnostics;
static uint64_t field_index;
// The Rust bridge rejects CARTELLO_TEST_DATA outside a marked temporary directory.
// Simulate return paths only, never put the GPU into an invalid state.
static bool test_present_failure;
static bool test_failure(const char *stage) {
  const char *requested = diagnostics && getenv("CARTELLO_TEST_DATA") ? getenv("CARTELLO_TEST_FAULT") : nullptr;
  return requested && !strcmp(requested, stage);
}


static RDP_DEVICE rdp_device;
static bool crop_letterbox;
static CALL_BACK callback;
static GFX_INFO gfx_info;
static const uint32_t *fragment_spirv;
static size_t fragment_size;

// RDRAM handed to parallel-rdp that the GPU may not have finished with yet
static RdramTracker rdram_tracker;
static bool synchronous_rdram_uploads;

// the timeline value that will cover commands enqueued now
static uint64_t mark_stamp() { return processor->get_timeline_value() + 1; }

// Upscaling reads full color and depth rows down to the lowest scissored
// line drawn (Renderer::update_deduced_height). Fallback uploads cover the
// same range rounded out to IncoherentPageSize. The tracker uses the possible
// GPU write ranges and the pages queued for readback. The renderer only queues
// depth readbacks through the last row of a depth-writing primitive. Each
// entry remembers the end already marked for its stamp.
struct FramebufferAccess {
  uint64_t stamp;
  uint32_t address;
  uint64_t end;

  void mark(uint32_t addr, uint32_t size, uint64_t s,
            RdramTracker::Access access, bool page_aligned) {
    if (size == 0)
      return;
    uint64_t begin = addr;
    uint64_t limit = begin + size;
    if (page_aligned) {
      constexpr uint64_t mask =
          RDP::ImplementationConstants::IncoherentPageSize - 1;
      begin &= ~mask;
      limit = (limit + mask) & ~mask;
    }
    if (stamp != s || address != addr)
      *this = {s, addr, begin};
    if (end < limit) {
      rdram_tracker.mark(end, limit - end, access, s);
      end = limit;
    }
  }
};
static FramebufferAccess color_access, depth_reads, depth_writes;

// A primitive covering pixels [x0, x1] x [y0, y1] before scissoring.
// Track direct primitive writes inside the scissor, in addition to the full
// row/page accesses above. The color buffer always counts as written (that
// also covers blender reads).
static void mark_primitive(int32_t x0, int32_t x1, int32_t y0, int32_t y1) {
  auto &fb = rdp_device.frame_buffer_info;
  // parallel-rdp stores I4 color buffers as one byte per pixel
  unsigned color_size_log2 =
      fb.framebuffer_pixel_size ? fb.framebuffer_pixel_size - 1 : 0;
  uint32_t bytes = 1u << color_size_log2;
  // Mirror framebuffer bases into physical RDRAM before clipping the ranges.
  uint32_t rdram_mask = gfx_info.RDRAM_SIZE - 1;
  uint32_t color_base = fb.framebuffer_address & rdram_mask;
  uint32_t depth_base = fb.depthbuffer_address & rdram_mask;
  uint64_t stamp = mark_stamp();

  y1 = std::min(y1, rdp_device.scissor_y_last);
  // First row the RDP can touch: primitives are clipped to the scissor top
  // (Renderer::allocate_span_jobs / compute_conservative_max_num_tiles).
  int32_t scissor_top = std::max(rdp_device.scissor_yh, 0);

  bool fallback = !processor->is_rdram_host_coherent();
  bool upscaled = gfx_info.upscale > 1;
  if (y1 >= 0 && (upscaled || fallback)) {
    using Access = RdramTracker::Access;
    if (fallback) {
      // Whole rows are tracked, but only from the scissor top down: the
      // RDP cannot touch anything above it, and games can keep live data
      // in the scissored-out rows. GPU writes only reach host memory
      // through the per-pixel write mask, which stays zero for pixels the
      // scissor clipped away.
      if (y1 >= scissor_top) {
        uint32_t stride = fb.framebuffer_width;
        uint32_t offset = stride * uint32_t(scissor_top);
        uint32_t size = stride * uint32_t(y1 - scissor_top + 1);
        color_access.mark(color_base + offset * bytes, size * bytes, stamp,
                          Access::Write, !synchronous_rdram_uploads);
        if (fb.depth_update && fb.depthbuffer_address != fb.framebuffer_address)
          depth_writes.mark(depth_base + offset * 2, size * 2, stamp,
                            Access::Write, !synchronous_rdram_uploads);
        else if (upscaled || !synchronous_rdram_uploads || fb.depth_compare ||
                 fb.depth_update)
          depth_reads.mark(depth_base + offset * 2, size * 2, stamp,
                           Access::Read, !synchronous_rdram_uploads);
      }
      return;
    }
    uint32_t pixels = fb.framebuffer_width * uint32_t(y1 + 1);
    uint32_t depth_size = 2u * pixels;
    color_access.mark(color_base, pixels * bytes, stamp, Access::Read, false);
    // The command was already enqueued. Only skip hazards when the
    // renderer actually redirected every depth read to the color range.
    if (!processor->uses_color_only_pass()) {
      // Direct import exposes the padding read by the word-aligned pre/post
      // passes. The tracker block already covers the aligned-down start.
      if ((fb.framebuffer_address & ~3u) != (fb.depthbuffer_address & ~3u)) {
        uint32_t pixel_mask = (4u >> color_size_log2) - 1u;
        uint32_t aligned_pixels = (pixels + pixel_mask) & ~pixel_mask;
        uint32_t aligned_end = (depth_base & ~3u) + 2u * aligned_pixels;
        depth_size =
            std::max(depth_base + depth_size, aligned_end) - depth_base;
      }
      depth_reads.mark(depth_base, depth_size, stamp, Access::Read, false);
    }
  }

  // The renderer includes the right scissor pixel in fill and copy modes.
  int32_t scissor_right = rdp_device.cycle_type >= 2
                              ? rdp_device.scissor_xl
                              : rdp_device.scissor_x_last;
  x0 = std::max(x0, rdp_device.scissor_xh);
  x1 = std::min({x1, scissor_right, int32_t(fb.framebuffer_width) - 1});
  y0 = std::max(y0, rdp_device.scissor_yh);
  if (x1 < x0 || y1 < y0)
    return;

  rdram_tracker.mark_rect(color_base, fb.framebuffer_width, bytes, x0, x1, y0,
                          y1, RdramTracker::Access::Write, stamp);

  if (fb.depth_update)
    rdram_tracker.mark_rect(depth_base, fb.framebuffer_width, 2, x0, x1, y0, y1,
                            RdramTracker::Access::Write, stamp);
  else if (fb.depth_compare && !upscaled)
    rdram_tracker.mark_rect(depth_base, fb.framebuffer_width, 2, x0, x1, y0, y1,
                            RdramTracker::Access::Read, stamp);
}

// Texture loads: parallel-rdp asks this about the RDRAM each TMEM upload
// reads, as the load is enqueued (see
// Renderer::set_texture_load_snapshot_filter). Accepted ranges are copied
// right away, so later writes to them don't have to wait for the GPU. Ranges
// the RDP still has pending writes to (render-to-texture) can't be copied from
// host memory; the GPU reads those in place, so they are marked as RDP reads.
static bool texture_load_snapshot_filter(uint32_t address, uint32_t length) {
  if (rdram_tracker.conflict(address, length, false) <=
      processor->get_completed_timeline())
    return true;
  rdram_tracker.mark(address, length, RdramTracker::Access::Read, mark_stamp());
  return false;
}

static TTF_Font *message_font;
static std::queue<Message> messages;

static float message_font_size = 25.0;
static float overlay_font_size = 12.0;

static TTF_Font *overlay_font;
#ifdef CARTELLO_ACHIEVEMENTS
static std::vector<const char *> achievement_challenge_indicators;
static Vulkan::ImageHandle achievement_challenge_indicator_image;
static Vulkan::ImageHandle achievement_progress_indicator_image;
static std::map<uint32_t, std::string> leaderboard_trackers;
static bool display_challenge_indicator;
#endif

// The VI already retains its previous scanout. Hold a reference for an
// on-demand copy, without a GPU readback or a fence in normal gameplay.
static Vulkan::ImageHandle game_image;
static Vulkan::ImageHandle fps_image;

typedef struct {
  float SourceSize[4];
  float OutputSize[4];
} Push;

static const unsigned cmd_len_lut[64] = {
    1, 1, 1, 1, 1, 1, 1, 1, 4, 6, 12, 14, 12, 14, 20, 22, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,  1,  1,  1,  2,  2,  1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,  1,  1,  1,  1,  1,  1, 1, 1, 1,
};

bool sdl_event_filter(void *userdata, SDL_Event *event) {
  if (event->type == SDL_EVENT_WINDOW_CLOSE_REQUESTED ||
      event->type == SDL_EVENT_TERMINATING || event->type == SDL_EVENT_QUIT) {
    callback.paused = false;
    callback.emu_running = false;
  } else if (event->type == SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED &&
             callback.emu_running) {
    wsi_platform->do_resize();

    if (message_font) {
      TTF_SetFontSize(message_font,
                      message_font_size * SDL_GetWindowDisplayScale(window));
    }
    if (overlay_font) {
      TTF_SetFontSize(overlay_font,
                      overlay_font_size *
                          SDL_GetWindowDisplayScale(window));
    }
  } else if (event->type == SDL_EVENT_MOUSE_MOTION) {
    callback.mouse_moved = true;
  } else if (event->type == SDL_EVENT_WINDOW_RESTORED) {
    if (callback.emu_running) {
      wsi_platform->do_resize();
    }
  } else if (event->type == SDL_EVENT_KEY_DOWN) {
    // Match MenuInput in the player. Only repeat navigation, never an action.
    if (callback.paused && !(event->key.mod & (SDL_KMOD_GUI | SDL_KMOD_ALT))) {
      switch (event->key.scancode) {
      case SDL_SCANCODE_UP: callback.menu_key = 1; return 0;
      case SDL_SCANCODE_DOWN: callback.menu_key = 2; return 0;
      case SDL_SCANCODE_LEFT: callback.menu_key = 3; return 0;
      case SDL_SCANCODE_RIGHT: callback.menu_key = 4; return 0;
      case SDL_SCANCODE_SPACE:
      case SDL_SCANCODE_KP_ENTER:
      case SDL_SCANCODE_RETURN:
        if (!event->key.repeat) callback.menu_key = 5;
        return 0;
      case SDL_SCANCODE_AC_BACK:
      case SDL_SCANCODE_ESCAPE:
        if (!event->key.repeat) callback.menu_key = 6;
        return 0;
      default: break;
      }
    }
    if (event->key.repeat)
      return 0;
    SDL_Event user_event;
    switch (event->key.scancode) {
    case SDL_SCANCODE_RETURN:
      if (event->key.mod & SDL_KMOD_ALT) {
        const bool fullscreen = SDL_GetWindowFlags(window) & SDL_WINDOW_FULLSCREEN;
        SDL_SetWindowFullscreen(window, !fullscreen);
      }
      break;
    case SDL_SCANCODE_F:
      if (event->key.mod & SDL_KMOD_ALT) {
        SDL_zero(user_event);
        user_event.type = SDL_EVENT_USER;
        user_event.user.code = USER_EVENT_FAST_FORWARD;
        SDL_PushEvent(&user_event);
      }
      break;
    case SDL_SCANCODE_P:
      if (event->key.mod & SDL_KMOD_ALT) {
        callback.paused = !callback.paused;
      }
      break;
    case SDL_SCANCODE_AC_BACK:
    case SDL_SCANCODE_ESCAPE:
      callback.paused = true;
      break;
    case SDL_SCANCODE_F1:
      callback.frame_rate = !callback.frame_rate;
      break;
    case SDL_SCANCODE_F4:
      crop_letterbox = !crop_letterbox;
      break;
    case SDL_SCANCODE_F5:
      SDL_zero(user_event);
      user_event.type = SDL_EVENT_USER;
      user_event.user.code = USER_EVENT_SAVE_STATE;
      SDL_PushEvent(&user_event);
      break;
    case SDL_SCANCODE_F6:
      SDL_zero(user_event);
      user_event.type = SDL_EVENT_USER;
      user_event.user.code = USER_EVENT_LOAD_REWIND;
      SDL_PushEvent(&user_event);
      break;
    case SDL_SCANCODE_F7:
      SDL_zero(user_event);
      user_event.type = SDL_EVENT_USER;
      user_event.user.code = USER_EVENT_LOAD_STATE;
      SDL_PushEvent(&user_event);
      break;
#ifdef CARTELLO_ACHIEVEMENTS
    case SDL_SCANCODE_F8:
      if (messages.empty())
        SDL_RunOnMainThread(ra_display_inprogress_achievements, nullptr, false);
      break;
    case SDL_SCANCODE_F9:
      display_challenge_indicator = !display_challenge_indicator;
      rdp_onscreen_message(
          std::format("Challenge indicators: {}",
                      display_challenge_indicator ? "ON" : "OFF")
              .c_str(),
          MESSAGE_VERY_SHORT);
      break;
#endif
    case SDL_SCANCODE_F12:
      callback.reset_game = true;
      break;
    case SDL_SCANCODE_LEFTBRACKET:
      if (event->key.mod & SDL_KMOD_ALT) {
        callback.decrease_input_delay = true;
      } else {
        callback.lower_volume = true;
      }
      break;
    case SDL_SCANCODE_RIGHTBRACKET:
      if (event->key.mod & SDL_KMOD_ALT) {
        callback.increase_input_delay = true;
      } else {
        callback.raise_volume = true;
      }
      break;
    case SDL_SCANCODE_SLASH:
      callback.frame_advance = true;
      break;
    case SDL_SCANCODE_0:
    case SDL_SCANCODE_1:
    case SDL_SCANCODE_2:
    case SDL_SCANCODE_3:
    case SDL_SCANCODE_4:
    case SDL_SCANCODE_5:
    case SDL_SCANCODE_6:
    case SDL_SCANCODE_7:
    case SDL_SCANCODE_8:
    case SDL_SCANCODE_9:
      if (event->key.mod & SDL_KMOD_ALT) {
        if (event->key.scancode == SDL_SCANCODE_0)
          callback.save_state_slot = 0;
        else
          callback.save_state_slot = event->key.scancode - SDL_SCANCODE_1 + 1;
      }
      break;
    default:
      break;
    }
  } else if (event->type == SDL_EVENT_USER) {
    switch (event->user.code) {
    case USER_EVENT_SAVE_STATE:
      callback.save_state = true;
      break;
    case USER_EVENT_LOAD_REWIND:
      callback.load_rewind = true;
      break;
    case USER_EVENT_LOAD_STATE:
      callback.load_state = true;
      break;
    case USER_EVENT_PREVIOUS_SLOT:
      callback.save_state_slot = (callback.save_state_slot + 9) % 10;
      break;
    case USER_EVENT_NEXT_SLOT:
      callback.save_state_slot = (callback.save_state_slot + 1) % 10;
      break;
    case USER_EVENT_PAUSE:
      callback.paused = !callback.paused;
      break;
    case USER_EVENT_FPS:
      callback.frame_rate = !callback.frame_rate;
      break;
    case USER_EVENT_EXIT_GAME:
      callback.paused = false;
      callback.emu_running = false;
      break;
    case USER_EVENT_FAST_FORWARD:
      callback.enable_speedlimiter = !callback.enable_speedlimiter;
      break;
    default:
      break;
    }
  } else if (event->type == SDL_EVENT_WILL_ENTER_BACKGROUND) {
    wsi->deinit_surface_and_swapchain();
  } else if (event->type == SDL_EVENT_RENDER_DEVICE_RESET) {
    wsi->init_surface_swapchain();
  }

  return 0;
}

void rdp_idle() { processor->idle(); }

static bool rdp_new_processor() {
  RDP::CommandProcessorFlags flags =
      RDP::COMMAND_PROCESSOR_FLAG_HOST_VISIBLE_HIDDEN_RDRAM_BIT |
      RDP::COMMAND_PROCESSOR_FLAG_HOST_VISIBLE_TMEM_BIT;

  if (gfx_info.upscale == 2) {
    flags |= RDP::COMMAND_PROCESSOR_FLAG_SUPER_SAMPLED_DITHER_BIT;
    flags |= RDP::COMMAND_PROCESSOR_FLAG_UPSCALING_2X_BIT;
  } else if (gfx_info.upscale == 4) {
    flags |= RDP::COMMAND_PROCESSOR_FLAG_SUPER_SAMPLED_DITHER_BIT;
    flags |= RDP::COMMAND_PROCESSOR_FLAG_UPSCALING_4X_BIT;
  } else if (gfx_info.upscale == 8) {
    flags |= RDP::COMMAND_PROCESSOR_FLAG_SUPER_SAMPLED_DITHER_BIT;
    flags |= RDP::COMMAND_PROCESSOR_FLAG_UPSCALING_8X_BIT;
  } else {
    gfx_info.upscale = 1;
  }

  processor = new RDP::CommandProcessor(wsi->get_device(), gfx_info.RDRAM, 0,
                                        gfx_info.RDRAM_SIZE,
                                        gfx_info.RDRAM_SIZE / 2, flags);
  if (!processor->device_is_supported())
    return false;
  g_tmem = processor->get_tmem();
  if (!g_tmem) {
    LOGE("Failed to get tmem\n");
    return false;
  }
  g_hidden_rdram = processor->begin_read_hidden_rdram();
  if (!g_hidden_rdram) {
    LOGE("Failed to get hidden_rdram\n");
    return false;
  }

  bool single_threaded =
      processor->set_texture_load_snapshot_filter(texture_load_snapshot_filter);
  if (!single_threaded)
    LOGE("Texture load snapshots need single-threaded command processing\n");

  synchronous_rdram_uploads =
      single_threaded && !processor->is_rdram_host_coherent();
  // Staging uploads that run on this thread cannot race CPU writes, so track
  // the blocks the GPU may write within each readback page in that mode.
  rdram_tracker.reset(gfx_info.RDRAM_SIZE,
                      synchronous_rdram_uploads
                          ? RDP::ImplementationConstants::IncoherentPageSize
                          : 0);
  if (synchronous_rdram_uploads)
    processor->set_rdram_write_mask_clear_callback(
        [](uint32_t page, uint64_t completed) {
          rdram_tracker.retire_readback_writes(page, completed);
        });
  color_access = {};
  depth_reads = {};
  depth_writes = {};
  return true;
}

static ImageHandle create_message_image(Vulkan::Device &device, int width,
                                        TTF_Font *font, const char *message) {
  if (strstr(message, "\n"))
    width = 0;

  SDL_Color fg = {255, 255, 255, 255};
  SDL_Color bg = {0, 0, 0, 0};
  SDL_Surface *surface =
      TTF_RenderText_LCD_Wrapped(font, message, 0, fg, bg, width);
  ImageCreateInfo info = ImageCreateInfo::immutable_2d_image(
      surface->w, surface->h, VK_FORMAT_B8G8R8A8_UNORM, false);
  ImageInitialData initial_data = {};
  initial_data.data = surface->pixels;
  initial_data.row_length = surface->pitch / 4;
  initial_data.image_height = surface->h;

  ImageHandle handle = device.create_image(info, &initial_data);
  SDL_DestroySurface(surface);
  return handle;
}

// The standalone renderer has no Granite filesystem. Use its public cache
// API, which checks the device UUID and checksum before reusing the payload.
static std::string pipeline_cache_path;
static constexpr size_t max_cache_bytes = 64 * 1024 * 1024;

// Match the image dyld actually loaded to the executable's own Frameworks.
static bool bundled_image(const char *name) {
  namespace fs = std::filesystem;
  std::error_code error;
  char executable[PATH_MAX];
  uint32_t size = sizeof(executable);
  if (_NSGetExecutablePath(executable, &size))
    return false;
  auto expected = fs::path(executable).parent_path().parent_path() / "Frameworks" / name;
  for (uint32_t i = 0; i < _dyld_image_count(); ++i) {
    const char *image = _dyld_get_image_name(i);
    if (image && fs::path(image).filename() == name && fs::equivalent(image, expected, error))
      return true;
  }
  return false;
}

static const char *open_pipeline_cache(Vulkan::Device &device, const char *path) {
  pipeline_cache_path.clear();
  if (!path)
    return "off";

  std::vector<uint8_t> bytes;
  std::ifstream file(path, std::ios::binary | std::ios::ate);
  const auto size = file.tellg();
  if (size > 0 && size <= std::streamoff(max_cache_bytes)) {
    bytes.resize(size_t(size));
    file.seekg(0);
    if (!file.read(reinterpret_cast<char *>(bytes.data()), size))
      bytes.clear();
  }
  const char *status = file && size > 0 ? "discarded" : "cold";
  const auto &props = device.get_gpu_properties();
  if (bytes.size() > VK_UUID_SIZE + sizeof(Util::Hash) &&
      !memcmp(bytes.data(), props.pipelineCacheUUID, VK_UUID_SIZE)) {
    Util::Hash expected;
    memcpy(&expected, bytes.data() + VK_UUID_SIZE, sizeof(expected));
    Util::Hasher hasher;
    constexpr size_t offset = VK_UUID_SIZE + sizeof(expected);
    hasher.data(bytes.data() + offset, bytes.size() - offset);
    if (hasher.get() == expected)
      status = "warm";
  }
  if (!device.init_pipeline_cache(bytes.data(), bytes.size())) {
    if (bytes.empty() || !device.init_pipeline_cache(nullptr, 0))
      return "off";
    status = "discarded";
  }
  pipeline_cache_path = path;
  return status;
}

static void save_pipeline_cache(Vulkan::Device &device) {
  if (pipeline_cache_path.empty())
    return;
  auto path = std::move(pipeline_cache_path);
  pipeline_cache_path.clear();
  const auto size = device.get_pipeline_cache_size();
  if (!size || size > max_cache_bytes)
    return;
  std::vector<uint8_t> bytes(size);
  if (!device.get_pipeline_cache_data(bytes.data(), bytes.size()))
    return;

  const auto tmp = path + "." + std::to_string(getpid()) + ".tmp";
  std::ofstream file(tmp, std::ios::binary | std::ios::trunc);
  file.write(reinterpret_cast<const char *>(bytes.data()), bytes.size());
  file.close();
  if (!file || std::rename(tmp.c_str(), path.c_str()) != 0)
    std::remove(tmp.c_str());
}

static bool init_apple_device(Vulkan::WSI &surface, const Context::SystemHandles &handles) {
  const bool mesa = gfx_info.expected_driver == VK_DRIVER_ID_MESA_KOSMICKRISP;
#ifndef CARTELLO_INTERNAL_MOLTENVK
  if (!mesa)
    return false;
#else
  if (!mesa && gfx_info.expected_driver != VK_DRIVER_ID_MOLTENVK)
    return false;
#endif
  bool configure = mesa;
  ContextOptions options = {};
  options.lean_memory_mode = mesa;
#ifdef CARTELLO_PROFILE
  AppleProfile::active = diagnostics && getenv("CARTELLO_TEST_DATA");
  if (AppleProfile::active) {
    if (const char *value = getenv("CARTELLO_PROFILE_STRIDE"))
      AppleProfile::readback_period = unsigned(std::max(1, atoi(value)));
    AppleProfile::trace = SDL_GetHintBoolean("CARTELLO_PROFILE_TRACE", false);
    if (SDL_GetHintBoolean("CARTELLO_SIGNPOSTS", false))
      AppleTrace::log = os_log_create("io.github.powerbeef.cartello.profile", OS_LOG_CATEGORY_POINTS_OF_INTEREST);
    options.lean_memory_mode = mesa && SDL_GetHintBoolean("CARTELLO_PROFILE_LEAN", true);
    options.memory_priorities = !(mesa && SDL_GetHintBoolean("CARTELLO_PROFILE_POOL", false));
    printf("CARTELLO_V1 PROFILE %d %d\n", options.lean_memory_mode, !options.memory_priorities);
  }
  configure |= AppleProfile::trace || AppleTrace::log;
#endif
  if (!configure)
    return surface.init_simple(1, handles);
  if (!surface.init_context_from_platform(1, handles))
    return false;
#ifdef CARTELLO_PROFILE
  if (AppleProfile::trace || AppleTrace::log)
    AppleTrace::install(surface.get_context());
#endif
  auto device = Util::make_handle<Vulkan::Device>();
  device->set_context(surface.get_context(), options);
  return surface.init_device(std::move(device)) && surface.init_surface_swapchain();
}

static const char *init_graphics(void *_window, GFX_INFO _gfx_info, const void *font,
              size_t font_size, uint32_t save_state_slot,
              bool enable_speedlimiter, const char *cache_path) {
  memset(&rdp_device, 0, sizeof(RDP_DEVICE));
  memset(&callback, 0, sizeof(CALL_BACK));

  window = (SDL_Window *)_window;
  SDL_SyncWindow(window);
  graphics_ready = first_present = valid_scanout = false;
  rdram_waits = 0;
  watching = SDL_AddEventWatch(sdl_event_filter, nullptr);
  if (!watching)
    return "event-watch";

  gfx_info = _gfx_info;

  if (gfx_info.crt) {
    fragment_spirv = crt_fragment_spirv;
    fragment_size = sizeof(crt_fragment_spirv);
  } else {
    fragment_spirv = plain_fragment_spirv;
    fragment_size = sizeof(plain_fragment_spirv);
  }

  wsi = new WSI;
  wsi_platform = new SDL_WSIPlatform;
  wsi_platform->set_window(window);
  wsi->set_platform(wsi_platform);
  if (gfx_info.vsync) {
    // VK_PRESENT_MODE_MAILBOX_KHR, fallback to VK_PRESENT_MODE_FIFO_KHR
    wsi->set_present_mode(PresentMode::UnlockedNoTearing);
  } else {
    // VK_PRESENT_MODE_MAILBOX_KHR, fallback to VK_PRESENT_MODE_IMMEDIATE_KHR
    wsi->set_present_mode(PresentMode::UnlockedMaybeTear);
  }
  wsi->set_backbuffer_srgb(false);
  diagnostics = gfx_info.expected_driver && SDL_GetHintBoolean("CARTELLO_DIAGNOSTICS", false);
  test_present_failure = test_failure("present");
  readback = diagnostics && SDL_GetHintBoolean("CARTELLO_READBACK", false);
  field_index = 0;
  if (readback)
    wsi->set_extra_usage_flags(VK_IMAGE_USAGE_TRANSFER_SRC_BIT);
  Context::SystemHandles handles = {};
  auto get_proc = (PFN_vkGetInstanceProcAddr)SDL_Vulkan_GetVkGetInstanceProcAddr();
  if (!get_proc || !::Vulkan::Context::init_loader(get_proc))
    return "loader";
  if (!init_apple_device(*wsi, handles))
    return "surface";
  auto &device = wsi->get_device();
  const auto &features = device.get_device_features();
  const auto &props = device.get_gpu_properties();
  if (gfx_info.expected_driver) {
    if (test_failure("surface"))
      return "surface";
    bool bundled = gfx_info.expected_driver == VK_DRIVER_ID_MESA_KOSMICKRISP &&
                   bundled_image("libvulkan.1.dylib") && bundled_image("libvulkan_kosmickrisp.dylib");
#ifdef CARTELLO_INTERNAL_MOLTENVK
    if (gfx_info.expected_driver == VK_DRIVER_ID_MOLTENVK)
      bundled = bundled_image("libMoltenVK.dylib");
#endif
    if (test_failure("identity") || !features.supports_driver_properties ||
        uint32_t(features.driver_id) != gfx_info.expected_driver || !bundled)
      return "identity";
    if (test_failure("storage") || !features.vk11_features.storageBuffer16BitAccess ||
        !features.vk12_features.storageBuffer8BitAccess)
      return "storage";
    auto alignment = features.host_memory_properties.minImportedHostPointerAlignment;
    if (features.supports_external_memory_host &&
        (!alignment || uintptr_t(gfx_info.RDRAM) % alignment || gfx_info.RDRAM_SIZE % alignment) &&
        SDL_GetHintBoolean("PARALLEL_RDP_ALLOW_EXTERNAL_HOST", true))
      return "alignment";
  }
#ifdef CARTELLO_PROFILE
  if (!AppleProfile::start(device))
    return "timestamps";
#endif
  auto cache = open_pipeline_cache(device, cache_path);
  if (test_failure("processor"))
    return "processor";
  if (!rdp_new_processor())
    return "processor";

  message_font =
      TTF_OpenFontIO(SDL_IOFromConstMem(font, font_size), true,
                     message_font_size * SDL_GetWindowDisplayScale(window));
  overlay_font =
      TTF_OpenFontIO(SDL_IOFromConstMem(font, font_size), true,
                     overlay_font_size *
                         SDL_GetWindowDisplayScale(window));
  if (!message_font || !overlay_font)
    return "font";
  if (test_failure("acquire"))
    return "acquire";
  if (!wsi->begin_frame())
    return "acquire";
  graphics_ready = true;
  if (gfx_info.expected_driver) {
    const auto &queues = device.get_queue_info();
    printf("CARTELLO_V1 GPU %u %u.%u.%u %s %s %s %s | %s | %s\n",
           unsigned(features.driver_id), VK_API_VERSION_MAJOR(props.apiVersion),
           VK_API_VERSION_MINOR(props.apiVersion), VK_API_VERSION_PATCH(props.apiVersion),
           processor->is_rdram_host_coherent() ? "import" : "copy", cache,
           queues.family_indices[QUEUE_INDEX_COMPUTE] == queues.family_indices[QUEUE_INDEX_GRAPHICS]
             ? "shared-family" : "separate-families",
           features.vk12_features.timelineSemaphore ? "timeline" : "fences",
           props.deviceName, features.vk12_props.driverInfo);
    if (diagnostics) {
      printf("CARTELLO_V1 ALLOCATOR %s\n", device.get_context_options().lean_memory_mode ? "lean" : "normal");
      printf("CARTELLO_V1 CAPS %u %u %u %u %u\n", features.vk11_props.subgroupSize,
             features.vk12_features.shaderInt8, features.enabled_features.shaderInt16,
             features.vk13_features.synchronization2, unsigned(device.get_swapchain_view().get_format()));
    }
    fflush(stdout);
  }
  callback.emu_running = true;
  callback.enable_speedlimiter = enable_speedlimiter;
  callback.paused = false;
  callback.save_state_slot = save_state_slot;
  crop_letterbox = false;

  messages = std::queue<Message>();

#ifdef CARTELLO_ACHIEVEMENTS
  display_challenge_indicator = true;
  achievement_challenge_indicators.clear();
  leaderboard_trackers.clear();
  achievement_challenge_indicator_image = Vulkan::ImageHandle();
  achievement_progress_indicator_image = Vulkan::ImageHandle();
#endif
  game_image.reset();
  fps_image = Vulkan::ImageHandle();
  callback.frame_rate = false;
  return nullptr;
}

const char *rdp_init(void *win, GFX_INFO info, const void *font, size_t size,
                     uint32_t slot, bool limiter, const char *cache_path) {
  const char *error = "processor";
  try {
    error = init_graphics(win, info, font, size, slot, limiter, cache_path);
  } catch (...) {
    graphics_ready = false;
  }
  if (error)
    rdp_close();
  return error;
}

void rdp_close() {
  if (graphics_ready && gfx_info.expected_driver) {
    printf("CARTELLO_V1 WAITS %llu\n", (unsigned long long)rdram_waits);
    fflush(stdout);
  }
  callback.frame_rate = false;

  g_tmem = nullptr;
  g_hidden_rdram = nullptr;

  messages = std::queue<Message>();
#ifdef CARTELLO_ACHIEVEMENTS
  achievement_challenge_indicator_image = Vulkan::ImageHandle();
  achievement_progress_indicator_image = Vulkan::ImageHandle();
#endif
  game_image.reset();
  fps_image = Vulkan::ImageHandle();

  if (message_font) {
    TTF_CloseFont(message_font);
    message_font = nullptr;
  }
  if (overlay_font) {
    TTF_CloseFont(overlay_font);
    overlay_font = nullptr;
  }
  if (processor) {
    delete processor;
    processor = nullptr;
  }
  if (wsi) {
#ifdef CARTELLO_PROFILE
    if (graphics_ready)
      AppleProfile::finish(wsi->get_device(), field_index);
#endif
    if (graphics_ready && !pipeline_cache_path.empty()) {
      try { save_pipeline_cache(wsi->get_device()); }
      catch (...) { LOGW("Skipping pipeline cache write.\n"); }
    }
    pipeline_cache_path.clear();
    delete wsi;
    wsi = nullptr;
  }
  if (wsi_platform) {
    delete wsi_platform;
    wsi_platform = nullptr;
  }

  if (watching)
    SDL_RemoveEventWatch(sdl_event_filter, nullptr);
  watching = graphics_ready = false;
}

static void calculate_viewport(float *x, float *y, float *width, float *height,
                               uint32_t display_height) {
  uint32_t display_width =
      gfx_info.widescreen ? display_height * 16 / 9 : display_height * 4 / 3;

  int w, h;
  SDL_GetWindowSizeInPixels(window, &w, &h);

  if (gfx_info.integer_scaling) {
    // Integer scaling path
    int scale_x = w / display_width;
    int scale_y = h / display_height;
    int scale = (scale_x < scale_y) ? scale_x : scale_y;
    if (scale < 1)
      scale = 1;

    // Calculate scaled dimensions
    int scaled_width = display_width * scale;
    int scaled_height = display_height * scale;

    *width = scaled_width;
    *height = scaled_height;

    // Center the viewport
    int integer_x = (w - *width) / 2.0f;
    int integer_y = (h - *height) / 2.0f;

    *x = integer_x;
    *y = integer_y;
  } else {
    // Regular scaling path - maintain aspect ratio
    float scale_x = w / (float)display_width;
    float scale_y = h / (float)display_height;
    float scale = (scale_x < scale_y) ? scale_x : scale_y;

    *width = display_width * scale;
    *height = display_height * scale;

    // Center the viewport
    *x = (w - *width) / 2.0f;
    *y = (h - *height) / 2.0f;
  }
}

#ifdef CARTELLO_ACHIEVEMENTS
static void draw_indicator(CommandBufferHandle cmd,
                           Vulkan::ImageHandle indicator_image, VkViewport vp) {
  cmd->set_texture(0, 0, indicator_image->get_view(),
                   Vulkan::StockSampler::NearestClamp);
  vp.x = vp.x + vp.width - indicator_image->get_width();
  vp.y = vp.y + vp.height - indicator_image->get_height();
  vp.height = indicator_image->get_height();
  vp.width = indicator_image->get_width();
  cmd->set_viewport(vp);

  cmd->draw(3);
}

#endif
static void draw_fps(CommandBufferHandle cmd, VkViewport vp) {
  cmd->set_texture(0, 0, fps_image->get_view(),
                   Vulkan::StockSampler::NearestClamp);
  vp.y = vp.y + vp.height - fps_image->get_height();
  vp.height = fps_image->get_height();
  vp.width = fps_image->get_width();
  cmd->set_viewport(vp);

  cmd->draw(3);
}

static void pop_message(void *userdata) { messages.pop(); }
static uint32_t pop_message_callback(void *userdata, SDL_TimerID timerID,
                                     uint32_t interval) {
  SDL_RunOnMainThread(pop_message, NULL, false);
  return 0;
}

static void render_frame(Vulkan::Device &device) {
  RDP::ScanoutOptions options = {};
  options.persist_frame_on_invalid_input = true;
  options.blend_previous_frame = !gfx_info.ssaa;
  options.upscale_deinterlacing = gfx_info.ssaa;
  if (gfx_info.ssaa) {
    switch (gfx_info.upscale) {
    case 2:
      options.downscale_steps = 1;
      break;
    case 4:
      options.downscale_steps = 2;
      break;
    case 8:
      options.downscale_steps = 3;
      break;
    default:
      options.downscale_steps = 0;
      break;
    }
  }

  if (crop_letterbox && gfx_info.widescreen) {
    options.crop_rect.enable = true;
    if (gfx_info.PAL) {
      options.crop_rect.top = 36;
      options.crop_rect.bottom = 36;
    } else {
      options.crop_rect.top = 30;
      options.crop_rect.bottom = 30;
    }
  }

  Vulkan::ImageHandle image;
  {
#ifdef CARTELLO_PROFILE
    AppleTrace::Scope scope("VI scanout", field_index);
#endif
    image = processor->scanout(options);
  }
  valid_scanout = bool(image);
  game_image = image;

  Vulkan::ResourceLayout vertex_layout = {};
  Vulkan::ResourceLayout fragment_layout = {};
  fragment_layout.output_mask = 1 << 0;
  fragment_layout.sets[0].sampled_image_mask = 1 << 0;
  if (gfx_info.crt)
    fragment_layout.push_constant_size = sizeof(Push);

  // This request is cached.
  auto *program =
      device.request_program(vertex_spirv, sizeof(vertex_spirv), fragment_spirv,
                             fragment_size, &vertex_layout, &fragment_layout);

  // Blit image on screen.
  auto cmd = device.request_command_buffer();
  {
    auto rp = device.get_swapchain_render_pass(
        Vulkan::SwapchainRenderPass::ColorOnly);
    cmd->begin_render_pass(rp);

    cmd->set_program(program);

    // Basic default render state.
    cmd->set_opaque_state();
    cmd->set_depth_test(false, false);
    cmd->set_cull_mode(VK_CULL_MODE_NONE);

    VkViewport vp = cmd->get_viewport();
    // If we don't have an image, we just get a cleared screen in the render
    // pass.
    if (image) {
      calculate_viewport(&vp.x, &vp.y, &vp.width, &vp.height,
                         image->get_height() /
                             (gfx_info.ssaa ? 1 : gfx_info.upscale));

      if (gfx_info.crt) {
        // Set shader parameters
        Push push = {
            {float(image->get_width()), float(image->get_height()),
             1.0f / float(image->get_width()),
             1.0f / float(image->get_height())},
            {vp.width, vp.height, 1.0f / vp.width, 1.0f / vp.height},
        };
        cmd->push_constants(&push, 0, sizeof(push));
      }

      cmd->set_texture(0, 0, image->get_view(),
                       Vulkan::StockSampler::NearestClamp);
      cmd->set_viewport(vp);
      // The vertices are constants in the shader.
      // Draws fullscreen quad using oversized triangle.
      cmd->draw(3);
    }
    if (!messages.empty()) {
      Message *message = &messages.front();
      if (!message->image) {
        message->image = create_message_image(device, vp.width, message_font,
                                              message->message.c_str());
        SDL_AddTimer(message->milliseconds, pop_message_callback, NULL);
      }
      cmd->set_texture(0, 0, message->image->get_view(),
                       Vulkan::StockSampler::NearestClamp);
      vp.x = floor(vp.x + (vp.width - message->image->get_width()) / 2);
      vp.y = vp.y + vp.height - message->image->get_height();
      vp.height = message->image->get_height();
      vp.width = message->image->get_width();
      cmd->set_viewport(vp);

      cmd->draw(3);
#ifdef CARTELLO_ACHIEVEMENTS
    } else if (achievement_progress_indicator_image) {
      draw_indicator(cmd, achievement_progress_indicator_image, vp);
    } else if (achievement_challenge_indicator_image &&
               display_challenge_indicator) {
      draw_indicator(cmd, achievement_challenge_indicator_image, vp);
#endif
    }

    if (messages.empty() && callback.frame_rate && fps_image) {
      draw_fps(cmd, vp);
    }

    cmd->end_render_pass();
  }
#ifdef CARTELLO_PROFILE
  const auto period = AppleProfile::readback_period;
#else
  constexpr unsigned period = 30;
#endif
  if (readback && image && (field_index % period == 0 || !first_present)) {
    AppleReadback::submit(device, cmd, *image, field_index);
    return;
  }
  device.submit(cmd);
}

void rdp_set_vi_register(uint32_t reg, uint32_t value) {
  processor->set_vi_register(RDP::VIRegister(reg), value);
}

void rdp_render_frame() {
  auto &device = wsi->get_device();
#ifdef CARTELLO_PROFILE
  AppleTrace::Scope scope("Render", field_index);
  const auto start = SDL_GetTicksNS();
#endif
  render_frame(device);
#ifdef CARTELLO_PROFILE
  AppleProfile::render_ns += SDL_GetTicksNS() - start;
#endif
}

bool rdp_update_screen() {
  if (SDL_GetWindowFlags(window) & SDL_WINDOW_MINIMIZED) {
    return true;
  }
#ifdef CARTELLO_PROFILE
  AppleTrace::Scope scope("Present and acquire", field_index);
  const auto start = SDL_GetTicksNS();
#endif
  bool success = wsi->end_frame() && wsi->begin_frame();
#ifdef CARTELLO_PROFILE
  AppleProfile::present_ns += SDL_GetTicksNS() - start;
#endif
  if (test_present_failure && first_present)
    success = false;
  if (!success) {
    graphics_ready = callback.emu_running = false;
    return false;
  }
  if (diagnostics) {
#ifdef CARTELLO_PROFILE
    AppleProfile::sample(wsi->get_device(), field_index, rdram_waits);
#endif
    printf("CARTELLO_V1 FIELD %llu %llu %d\n", (unsigned long long)field_index++,
           (unsigned long long)SDL_GetTicksNS(), valid_scanout);
    fflush(stdout);
  }
  if (gfx_info.expected_driver && valid_scanout && !first_present &&
      wsi->get_last_submitted_present_id()) {
    first_present = true;
    puts("CARTELLO_V1 PRESENT");
    fflush(stdout);
  }
  return true;
}

bool rdp_capture(void (*receive)(const uint8_t *, uint32_t, uint32_t)) {
  if (!graphics_ready || !game_image || !receive ||
      game_image->get_format() != VK_FORMAT_R8G8B8A8_UNORM)
    return false;
  try {
    auto &device = wsi->get_device();
    auto cmd = device.request_command_buffer();
    auto sample = AppleReadback::capture(device, *cmd, *game_image,
                                         VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL);
    if (!sample.buffer) {
      device.submit(cmd);
      return false;
    }
    cmd->barrier(VK_PIPELINE_STAGE_2_COPY_BIT, VK_ACCESS_2_TRANSFER_WRITE_BIT,
                 VK_PIPELINE_STAGE_2_HOST_BIT, VK_ACCESS_2_HOST_READ_BIT);
    Vulkan::Fence fence;
    device.submit(cmd, &fence);
    if (!fence)
      return false;
    fence->wait();
    auto *rgba = static_cast<const uint8_t *>(
        device.map_host_buffer(*sample.buffer, MEMORY_ACCESS_READ_BIT));
    if (!rgba)
      return false;
    receive(rgba, sample.width, sample.height);
    device.unmap_host_buffer(*sample.buffer, MEMORY_ACCESS_READ_BIT);
    return true;
  } catch (...) {
    return false;
  }
}

CALL_BACK rdp_peek_callback() { return callback; }

CALL_BACK rdp_check_callback() {
  CALL_BACK return_value = callback;
  callback.save_state = false;
  callback.load_rewind = false;
  callback.load_state = false;
  callback.reset_game = false;
  callback.lower_volume = false;
  callback.raise_volume = false;
  callback.decrease_input_delay = false;
  callback.increase_input_delay = false;
  callback.frame_advance = false;
  callback.mouse_moved = false;
  callback.menu_key = 0;
  return return_value;
}

void rdp_check_rdram(uint32_t address, uint32_t length, bool write) {
  uint64_t completed = processor->get_completed_timeline();
  // fast path: everything the RDP has touched is already done
  if (rdram_tracker.max_stamp() <= completed)
    return;

  uint64_t stamp = rdram_tracker.conflict(address, length, write);
  if (stamp <= completed)
    return;
#ifdef CARTELLO_PROFILE
  AppleTrace::Scope scope("RDRAM conflict", field_index);
  // Include the submission that resolves the hazard. Leave the common,
  // conflict-free path alone.
  const auto start = SDL_GetTicksNS();
#endif
  // Signal the queued commands if they haven't been submitted yet.
  if (stamp > processor->get_timeline_value())
    processor->signal_timeline();
  ++rdram_waits;
  processor->wait_for_timeline(stamp);
#ifdef CARTELLO_PROFILE
  AppleProfile::conflict_ns += SDL_GetTicksNS() - start;
#endif
}

size_t rdp_state_size() {
  return sizeof(RDP_DEVICE) + 0x1000 + processor->get_hidden_rdram_size() +
         sizeof(RDP::CommandProcessor::RenderStateSnapshot);
}

void rdp_save_state(uint8_t *state) {
  memcpy(state, &rdp_device, sizeof(RDP_DEVICE));

  if (g_tmem) {
    memcpy(state + sizeof(RDP_DEVICE), g_tmem, 0x1000);
  }

  if (g_hidden_rdram) {
    memcpy(state + sizeof(RDP_DEVICE) + 0x1000, g_hidden_rdram,
           processor->get_hidden_rdram_size());
  }

  RDP::CommandProcessor::RenderStateSnapshot snapshot = {};
  processor->save_render_state(snapshot);
  memcpy(state + sizeof(RDP_DEVICE) + 0x1000 +
             processor->get_hidden_rdram_size(),
         &snapshot, sizeof(snapshot));
}

void rdp_load_state(GFX_INFO _gfx_info, const uint8_t *state,
                    size_t state_size) {
  gfx_info = _gfx_info;
  if (state_size < rdp_state_size()) {
    return;
  }
  memcpy(&rdp_device, state, sizeof(RDP_DEVICE));

  if (g_tmem) {
    memcpy(g_tmem, state + sizeof(RDP_DEVICE), 0x1000);
  }

  if (g_hidden_rdram) {
    memcpy(g_hidden_rdram, state + sizeof(RDP_DEVICE) + 0x1000,
           processor->get_hidden_rdram_size());
  }

  RDP::CommandProcessor::RenderStateSnapshot snapshot = {};
  memcpy(&snapshot,
         state + sizeof(RDP_DEVICE) + 0x1000 +
             processor->get_hidden_rdram_size(),
         sizeof(snapshot));
  processor->load_render_state(snapshot);
}

static void push_onscreen_message(void *data) {
  Message *message = (Message *)data;
  messages.push(*message);
  delete message;
}

void rdp_onscreen_message(const char *message, MESSAGE_LENGTH milliseconds) {
  Message *data = new Message;
  data->message = message;
  data->milliseconds = static_cast<uint64_t>(milliseconds);
  data->image = Vulkan::ImageHandle();
  SDL_RunOnMainThread(push_onscreen_message, data, false);
}

// Rough RDP timing model used to schedule the DP interrupt after SyncFull.
// busy_until tracks when the RDP will finish its queued work, so that work
// overlapping earlier submissions is not counted twice.
// Each primitive costs its (scissor-clipped) pixel count divided by the fill
// rate of the current cycle type, plus a small fixed setup cost. Fill and copy
// modes write 64 bits per clock; 1-cycle mode is ~1 pixel per clock and
// 2-cycle mode ~2 clocks per pixel. Texture loads move 64 bits per clock.
static const uint64_t RDP_PRIMITIVE_SETUP_CLOCKS = 16;
// Each scanline of a texture load or textured rectangle is a separate RDRAM
// transfer, which pays a fixed overhead on top of its data.
static const uint64_t RDP_SCANLINE_CLOCKS = 16;
// SyncLoad / SyncPipe / SyncTile / SyncFull wait for the pipeline to drain.
static const uint64_t RDP_SYNC_CLOCKS = 50;

// RDP clocks (62.5 MHz) to CPU cycles (93.75 MHz)
static void rdp_add_busy(uint64_t clocks) {
  rdp_device.busy_until += clocks * 3 / 2;
}

static uint64_t rdp_pixel_clocks(uint64_t pixels) {
  switch (rdp_device.cycle_type) {
  case 0: // 1-cycle
    return pixels;
  case 1: // 2-cycle
    return pixels * 2;
  default: { // copy / fill: 64 bits per clock
    uint32_t bits = 4u << rdp_device.frame_buffer_info.framebuffer_pixel_size;
    return (pixels * bits + 63) / 64;
  }
  }
}

// number of scanlines in [top, bottom) that are actually rasterized: in
// interlaced field mode only the odd or even lines are drawn
static uint64_t rdp_scissor_rows(int32_t top, int32_t bottom) {
  if (bottom <= top)
    return 0;
  if (!rdp_device.scissor_field)
    return uint64_t(bottom - top);
  // count lines y in [top, bottom) with (y & 1) == keep_odd
  int32_t p = int32_t(rdp_device.scissor_keep_odd);
  auto lines_below = [p](int32_t y) { return (y - p + 1) >> 1; };
  return uint64_t(lines_below(bottom) - lines_below(top));
}

// coordinates are in 10.2 (rectangles) or s11.2 (triangle Y) fixed point
static uint64_t rdp_clipped_area(int32_t xh, int32_t yh, int32_t xl,
                                 int32_t yl) {
  xh = std::max(xh >> 2, rdp_device.scissor_xh);
  yh = std::max(yh >> 2, rdp_device.scissor_yh);
  xl = std::min(xl >> 2, rdp_device.scissor_xl);
  yl = std::min(yl >> 2, rdp_device.scissor_yl);
  if (xl <= xh)
    return 0;
  return uint64_t(xl - xh) * rdp_scissor_rows(yh, yl);
}

static uint64_t rdp_rectangle_pixels(uint32_t w1, uint32_t w2) {
  int32_t xl = (w1 >> 12) & 0xFFF, yl = w1 & 0xFFF;
  int32_t xh = (w2 >> 12) & 0xFFF, yh = w2 & 0xFFF;
  if (rdp_device.cycle_type >= 2) { // copy/fill include the last row/column
    xl += 4;
    yl += 4;
  }
  return rdp_clipped_area(xh, yh, xl, yl);
}

// number of scanlines a rectangle covers after scissoring
static uint64_t rdp_rectangle_rows(uint32_t w1, uint32_t w2) {
  int32_t yl = w1 & 0xFFF, yh = w2 & 0xFFF;
  if (rdp_device.cycle_type >= 2) // copy/fill include the last row
    yl += 4;
  return rdp_scissor_rows(std::max(yh >> 2, rdp_device.scissor_yh),
                          std::min(yl >> 2, rdp_device.scissor_yl));
}

static int32_t sign_extend_14(uint32_t v) { return int32_t(v << 18) >> 18; }

// area of a triangle from its edge coefficients: half of height times the
// span width at the middle vertex
static uint64_t rdp_triangle_pixels(const uint32_t *cmd) {
  int32_t yl = sign_extend_14(cmd[0]);
  int32_t ym = sign_extend_14(cmd[1] >> 16);
  int32_t yh = sign_extend_14(cmd[1]);
  int32_t xl = int32_t(cmd[2]);
  int32_t xh = int32_t(cmd[4]);
  int32_t dxhdy = int32_t(cmd[5]);
  int64_t major_x_at_ym = int64_t(xh) + int64_t(dxhdy) * (ym - yh) / 4;
  int64_t width = std::llabs(major_x_at_ym - xl) >> 16;
  int32_t sxh = rdp_device.scissor_xh, sxl = rdp_device.scissor_xl;
  width = std::min<int64_t>(width, std::max(sxl - sxh, 0));
  int32_t top = std::max(yh >> 2, rdp_device.scissor_yh);
  int32_t bottom = std::min(yl >> 2, rdp_device.scissor_yl);
  return uint64_t(width) * rdp_scissor_rows(top, bottom) / 2;
}

// keep busy_until relative to COUNT when the CPU rewrites COUNT
void rdp_translate_busy_until(uint64_t old_count, uint64_t new_count) {
  uint64_t remaining =
      rdp_device.busy_until > old_count ? rdp_device.busy_until - old_count : 0;
  rdp_device.busy_until = new_count + remaining;
}

uint64_t rdp_process_commands(uint64_t now) {
  uint64_t interrupt_timer = 0;

  // the RDP starts on this batch once it has finished any earlier work
  if (rdp_device.busy_until < now)
    rdp_device.busy_until = now;

  const uint32_t DP_CURRENT = *gfx_info.DPC_CURRENT_REG & 0x00FFFFF8;
  const uint32_t DP_END = *gfx_info.DPC_END_REG & 0x00FFFFF8;

  int length = DP_END - DP_CURRENT;
  if (length <= 0)
    return interrupt_timer;

  length = unsigned(length) >> 3;
  if ((rdp_device.cmd_ptr + length) & ~(0x0003FFFF >> 3))
    return interrupt_timer;

  uint32_t offset = DP_CURRENT;
  if (*gfx_info.DPC_STATUS_REG & DP_STATUS_XBUS_DMA) {
    do {
      offset &= 0xFF8;
      rdp_device.cmd_data[2 * rdp_device.cmd_ptr + 0] = SDL_Swap32BE(
          *reinterpret_cast<const uint32_t *>(gfx_info.DMEM + offset));
      rdp_device.cmd_data[2 * rdp_device.cmd_ptr + 1] = SDL_Swap32BE(
          *reinterpret_cast<const uint32_t *>(gfx_info.DMEM + offset + 4));
      offset += sizeof(uint64_t);
      rdp_device.cmd_ptr++;
    } while (--length > 0);
  } else {
    if (DP_END > 0x7ffffff || DP_CURRENT > 0x7ffffff) {
      return interrupt_timer;
    } else {
      do {
        offset &= (gfx_info.RDRAM_SIZE - 1) & ~uint32_t(7);
        rdp_device.cmd_data[2 * rdp_device.cmd_ptr + 0] =
            *reinterpret_cast<const uint32_t *>(gfx_info.RDRAM + offset);
        rdp_device.cmd_data[2 * rdp_device.cmd_ptr + 1] =
            *reinterpret_cast<const uint32_t *>(gfx_info.RDRAM + offset + 4);
        offset += sizeof(uint64_t);
        rdp_device.cmd_ptr++;
      } while (--length > 0);
    }
  }

  while (rdp_device.cmd_cur - rdp_device.cmd_ptr < 0) {
    uint32_t w1 = rdp_device.cmd_data[2 * rdp_device.cmd_cur];
    uint32_t w2 = rdp_device.cmd_data[2 * rdp_device.cmd_cur + 1];
    uint32_t command = (w1 >> 24) & 63;
    int cmd_length = cmd_len_lut[command];

    if (rdp_device.cmd_ptr - rdp_device.cmd_cur - cmd_length < 0) {
      *gfx_info.DPC_START_REG = *gfx_info.DPC_CURRENT_REG =
          *gfx_info.DPC_END_REG;
      return interrupt_timer;
    }

    if (command >= 8)
      processor->enqueue_command(cmd_length * 2,
                                 &rdp_device.cmd_data[2 * rdp_device.cmd_cur]);

    if (command >= 0x26 && command <= 0x29) { // Sync{Load,Pipe,Tile,Full}
      rdp_add_busy(RDP_SYNC_CLOCKS);
    } else if (command >= 0x08 && command <= 0x0F) {
#ifdef CARTELLO_PROFILE
      AppleProfile::triangles++;
#endif
      rdp_add_busy(RDP_PRIMITIVE_SETUP_CLOCKS +
                   rdp_pixel_clocks(rdp_triangle_pixels(
                       &rdp_device.cmd_data[2 * rdp_device.cmd_cur])));
    } else if (command == 0x24 || command == 0x25) { // TextureRectangle(Flip)
#ifdef CARTELLO_PROFILE
      AppleProfile::rectangles++;
#endif
      rdp_add_busy(RDP_PRIMITIVE_SETUP_CLOCKS +
                   rdp_pixel_clocks(rdp_rectangle_pixels(w1, w2)) +
                   rdp_rectangle_rows(w1, w2) * RDP_SCANLINE_CLOCKS);
    } else if (command == 0x36) { // FillRectangle
      rdp_add_busy(RDP_PRIMITIVE_SETUP_CLOCKS +
                   rdp_pixel_clocks(rdp_rectangle_pixels(w1, w2)));
    } else if (command == 0x30) { // LoadTLUT
      uint32_t sl = ((w1 >> 12) & 0xFFF) >> 2;
      uint32_t sh = ((w2 >> 12) & 0xFFF) >> 2;
      uint32_t entries = sh >= sl ? sh - sl + 1 : 0;
      // Each 16-bit palette entry is replicated into one 64-bit TMEM word.
      rdp_add_busy(RDP_PRIMITIVE_SETUP_CLOCKS + RDP_SCANLINE_CLOCKS + entries);
    } else if (command == 0x33 || command == 0x34) { // LoadBlock / LoadTile
      uint32_t sl = (w1 >> 12) & 0xFFF, tl = w1 & 0xFFF;
      uint32_t sh = (w2 >> 12) & 0xFFF, th = w2 & 0xFFF;
      uint64_t texels = command == 0x33
                            ? uint64_t(sh >= sl ? sh - sl + 1 : 0)
                            : uint64_t(sh >= sl ? ((sh - sl) >> 2) + 1 : 0) *
                                  uint64_t(th >= tl ? ((th - tl) >> 2) + 1 : 0);
      // LoadBlock is one contiguous transfer; LoadTile fetches row by row
      uint64_t rows =
          command == 0x33 ? 1 : uint64_t(th >= tl ? ((th - tl) >> 2) + 1 : 0);
      uint32_t bits = 4u << rdp_device.frame_buffer_info.texture_pixel_size;
      rdp_add_busy(RDP_PRIMITIVE_SETUP_CLOCKS + (texels * bits + 63) / 64 +
                   rows * RDP_SCANLINE_CLOCKS);
    }

    switch (RDP::Op(command)) {
    case RDP::Op::FillTriangle:
    case RDP::Op::FillZBufferTriangle:
    case RDP::Op::TextureTriangle:
    case RDP::Op::TextureZBufferTriangle:
    case RDP::Op::ShadeTriangle:
    case RDP::Op::ShadeZBufferTriangle:
    case RDP::Op::ShadeTextureTriangle:
    case RDP::Op::ShadeTextureZBufferTriangle: {
      // s11.2 Y range, rows [yh, yl); X is only bounded by the scissor
      int32_t yl = sign_extend_14(w1), yh = sign_extend_14(w2);
      mark_primitive(0, INT32_MAX, yh >> 2, (yl - 1) >> 2);
    } break;
    case RDP::Op::TextureRectangle:
    case RDP::Op::TextureRectangleFlip:
    case RDP::Op::FillRectangle: {
      // 10.2 coordinates; copy/fill modes include the last row and column
      int32_t xl = (w1 >> 12) & 0xFFF, yl = w1 & 0xFFF;
      int32_t xh = (w2 >> 12) & 0xFFF, yh = w2 & 0xFFF;
      bool copy_fill = rdp_device.cycle_type >= 2;
      if (copy_fill)
        yl |= 3;
      mark_primitive(xh >> 2, copy_fill ? xl >> 2 : (xl - 1) >> 2, yh >> 2,
                     (yl - 1) >> 2);
    } break;
    case RDP::Op::SetColorImage:
      rdp_device.frame_buffer_info.framebuffer_address = (w2 & 0x00FFFFFF);
      rdp_device.frame_buffer_info.framebuffer_pixel_size = (w1 >> 19) & 0x3;
      rdp_device.frame_buffer_info.framebuffer_width = (w1 & 0x3FF) + 1;
      break;
    case RDP::Op::SetMaskImage:
      rdp_device.frame_buffer_info.depthbuffer_address = (w2 & 0x00FFFFFF);
      break;
    case RDP::Op::SetTextureImage:
      rdp_device.frame_buffer_info.texture_pixel_size = (w1 >> 19) & 0x3;
      break;
    case RDP::Op::SetScissor: {
      uint32_t upper_left_x = ((w1 >> 12) & 0xFFF) >> 2;
      uint32_t upper_left_y = (w1 & 0xFFF) >> 2;
      uint32_t lower_right_x = ((w2 >> 12) & 0xFFF) >> 2;
      uint32_t lower_right_y = (w2 & 0xFFF) >> 2;
      rdp_device.scissor_xh = upper_left_x;
      rdp_device.scissor_yh = upper_left_y;
      rdp_device.scissor_xl = lower_right_x;
      rdp_device.scissor_yl = lower_right_y;
      rdp_device.scissor_field = (w2 >> 25) & 1;
      rdp_device.scissor_keep_odd = (w2 >> 24) & 1;

      // Last pixels for the exclusive edges of the 10.2 scissor.
      // Fill and copy use scissor_xl for their inclusive right edge.
      rdp_device.scissor_x_last = (int32_t((w2 >> 12) & 0xFFF) - 1) >> 2;
      rdp_device.scissor_y_last = (int32_t(w2 & 0xFFF) - 1) >> 2;
    } break;
    case RDP::Op::SetOtherModes: {
      uint8_t cycle_type = (w1 >> 20) & 3;
      rdp_device.cycle_type = cycle_type;
      // z_compare_en is bit 4, z_update_en is bit 5; ignored in copy/fill
      bool depth_allowed = (cycle_type & 2) == 0;
      rdp_device.frame_buffer_info.depth_compare =
          depth_allowed && (w2 & (1u << 4));
      rdp_device.frame_buffer_info.depth_update =
          depth_allowed && (w2 & (1u << 5));
    } break;
    case RDP::Op::SyncFull:
      processor->signal_timeline();
      // SyncFull itself adds RDP_SYNC_CLOCKS, so busy_until > now here
      interrupt_timer = rdp_device.busy_until - now;
      break;
    default:
      break;
    }

    rdp_device.cmd_cur += cmd_length;
  }

  rdp_device.cmd_ptr = 0;
  rdp_device.cmd_cur = 0;
  *gfx_info.DPC_CURRENT_REG = *gfx_info.DPC_END_REG;

  return interrupt_timer;
}

static void rdp_set_fps_callback(void *userdata) {
  FPS_DATA *data = (FPS_DATA *)userdata;
  if (!wsi) {
    delete data;
    return;
  }
  fps_image = create_message_image(
      wsi->get_device(), 0, overlay_font,
      std::format("FPS: {} VI/S: {}", data->fps, data->vis).c_str());
  delete data;
}

void rdp_set_fps(uint32_t fps, uint32_t vis) {
  if (callback.frame_rate) {
    FPS_DATA *data = new FPS_DATA;
    data->fps = fps;
    data->vis = vis;
    SDL_RunOnMainThread(rdp_set_fps_callback, data, false);
  }
}

#ifdef CARTELLO_ACHIEVEMENTS
static void update_challenge_indicator() {
  std::string message;
  for (const auto &leaderboard_tracker : leaderboard_trackers) {
    message += leaderboard_tracker.second;
    message += '\n';
  }

  if (!leaderboard_trackers.empty() &&
      !achievement_challenge_indicators.empty()) {
    message += "---\n";
  }

  const auto &v = achievement_challenge_indicators;
  for (size_t i = 0; i < std::min<size_t>(v.size(), 5); ++i) {
    message += v[i];
    message += '\n';
  }

  if (message.empty()) {
    achievement_challenge_indicator_image = Vulkan::ImageHandle();
  } else {
    achievement_challenge_indicator_image = create_message_image(
        wsi->get_device(), 0, overlay_font,
        message.c_str());
  }
}

void achievement_challenge_indicator_add(const char *achievement_title) {
  achievement_challenge_indicators.push_back(achievement_title);
  update_challenge_indicator();
}

void achievement_challenge_indicator_remove(const char *achievement_title) {
  std::erase(achievement_challenge_indicators, achievement_title);
  update_challenge_indicator();
}

void achievement_progress_add(const char *achievement_title,
                              const char *progress) {
  std::string message = std::format("{}: {}", achievement_title, progress);
  achievement_progress_indicator_image =
      create_message_image(wsi->get_device(), 0, message_font, message.c_str());
}

void achievement_progress_remove() {
  achievement_progress_indicator_image = Vulkan::ImageHandle();
}

void leaderboard_tracker_add(uint32_t id, const char *title,
                             const char *display) {
  if (title) {
    leaderboard_trackers[id] = std::format("{}: {}", title, display);
    update_challenge_indicator();
  }
}

void leaderboard_tracker_remove(uint32_t id) {
  leaderboard_trackers.erase(id);
  update_challenge_indicator();
}
#endif
