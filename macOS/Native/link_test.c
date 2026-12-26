// Build the exact machine publisher in its own disposable, hardened process.
#define CARTELLO_MACHINE
#include "execution.c"
#include <assert.h>

static unsigned run(uint64_t *cursor, uint32_t immediate) {
    const uint32_t words[8] = {0x24210000u | immediate};
    uint64_t regs[32] = {0, 5}, value = UINT64_MAX;
    unsigned status = cartello_leaf(regs, &words, 1, &value, cursor);
    assert(status && value == 0 && regs[1] == 5 + (uint64_t)(int16_t)immediate);
    return status;
}

int main(void) {
    assert(cartello_begin());
    uint64_t cursor = 0;
    assert(run(&cursor, 1) == 1);
    uint64_t first = cursor;
    assert(run(&cursor, 2) == 1);
    uint64_t second = cursor;
    assert(run(&cursor, 1) == 2);
    assert(run(&cursor, 2) == 3);
    assert(run(&cursor, 1) == 3);
    // Same control flow, changed guest bytes. The old edge is ineligible.
    assert(run(&cursor, 3) == 1);
    cursor = first;
    assert(run(&cursor, 2) == 2);
    // Replace all ways in the target set, keeping the predecessor hot.
    unsigned collisions = 0;
    for (uint32_t imm=4; imm<=65535 && collisions<ways; ++imm) {
        uint32_t key = (1u ^ (0x24210000u | imm)) * 2654435761u;
        if (key >> 22 == token_slot(second)/ways) {
            cursor = 0;
            assert(run(&cursor, imm) == 1);
            ++collisions;
        }
    }
    assert(collisions == ways && !live(second) && live(first));
    cursor = first;
    assert(run(&cursor, 2) == 1 && cursor != second);
    cartello_forget();
    assert(!live(cursor) && !live(first));
    generation = UINT64_MAX >> slot_bits;
    assert(run(&cursor, 4) == 1 && generation == 1);
    assert(run(&cursor, 4) == 2);
    assert(run(&cursor, 4) == 3);
    puts("Linked dispatch, mutation, eviction, reset and generation rollover passed");
}
