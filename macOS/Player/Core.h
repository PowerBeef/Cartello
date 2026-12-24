#pragma once
#include <stdint.h>

// Called synchronously on the player main thread. Port numbers are zero-based.
// Input is the N64 controller word with bit 15 reserved for the hotkey modifier.
int32_t gopher64_play_v2(const char *path, const char *settings, uint32_t driver,
                      uint32_t (*read_pad)(uint32_t),
                      void (*rumble)(uint32_t, uint32_t),
                      int32_t (*command)(void));
