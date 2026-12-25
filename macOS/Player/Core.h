#pragma once
#include <stdbool.h>
#include <stdint.h>

// Passed only while the interactive pause menu is open. The struct is
// borrowed by the command callback and never stored in a game state.
typedef struct {
    int64_t modified; // Unix seconds, zero for an empty slot.
    uint32_t slot;
    uint32_t key;     // MenuInput
    float volume;
    int32_t result;   // 1 saved, -1 save failed, -2 load failed
    bool fast_forward;
    bool frame_rate;
    const char *cheat_id; // Borrowed CRC1-CRC2-C:region from the running cartridge.
} CartelloMenuState;

// All callbacks run synchronously on the player main thread. Input bit 15
// is reserved for shortcuts. Port numbers are zero-based.
int32_t cartello_play_v3(const char *path, const char *settings, uint32_t driver,
                      uint32_t (*read_pad)(uint32_t),
                      void (*rumble)(uint32_t, uint32_t),
                      int32_t (*command)(const CartelloMenuState *));

// The RGBA8 image is valid only for the duration of the receive callback.
bool cartello_capture(void (*receive)(const uint8_t *, uint32_t, uint32_t));
