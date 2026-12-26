// Disposable feasibility executable. No executable mapping in the library or updater.
#include <libkern/OSCacheControl.h>
#include <pthread.h>
#include <stdint.h>
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

enum { max_guest = 8, max_native = 52, bank_words = 3072 };
extern bool cartello_emit_kernels(uint32_t (*)[bank_words], size_t);
static uint32_t *bank;
extern size_t cartello_emit_alu(const uint32_t (*)[max_guest], size_t, uint32_t (*)[max_native]);

struct Request {
    uint32_t words[max_guest];
    size_t count;
};
static struct Request request;
static uint32_t *arena;
static size_t written;
typedef uint64_t (*Leaf)(uint64_t *);
#ifdef CARTELLO_MACHINE
// One emulator thread. A slot holds an immutable register-only template. Its
// key is the complete fetched sequence, never a guest address or a pointer into guest RAM.
enum { ways = 4, sets = 1024, slots = ways * sets, stride = 64 };
_Static_assert(max_native <= stride, "slot overflow");
static struct Request tags[slots];
static size_t slot;
static unsigned char replace[sets];
#endif

// Single emulation thread. The caller never supplies a destination, executable
// bytes or function pointers. Publish only a validated leaf from a private copy.
static int publish(void *context) {
    if (context != &request || !arena) return 1;
    const struct Request copy = request;
    uint32_t code[max_native];
    size_t count = cartello_emit_alu(&copy.words, copy.count, &code);
    if (!count || count > max_native) return 1;
#ifdef CARTELLO_MACHINE
    if (slot >= slots || !copy.count || copy.count > max_guest) return 1;
    memcpy(arena + slot * stride, code, count * sizeof(*code));
#else
    memcpy(arena, code, count * sizeof(*code));
#endif
    written = count * sizeof(*code);
    return 0;
}
// Install the fixed transfer and COP1 templates before any replaceable
// slots become executable. The two writers never share a destination.
static int initialize(void *context) {
    if (context != &request || !bank || arena) return 1;
    return !cartello_emit_kernels((uint32_t (*)[bank_words])bank, bank_words);
}
PTHREAD_JIT_WRITE_ALLOW_CALLBACKS_NP(publish, initialize);

static bool install(void *region) {
    bank = region;
    if (pthread_jit_write_with_callback_np(initialize, &request)) return false;
    sys_icache_invalidate(bank, bank_words * sizeof(uint32_t));
    arena = bank + bank_words;
    return true;
}

#ifdef CARTELLO_MACHINE
const uint32_t *cartello_begin(void) {
    if (arena) return NULL;
    void *region = mmap(NULL, (bank_words + slots * stride) * sizeof(uint32_t),
                         PROT_READ | PROT_WRITE | PROT_EXEC,
                         MAP_PRIVATE | MAP_ANON | MAP_JIT, -1, 0);
    if (region == MAP_FAILED) return NULL;
    if (!install(region)) {
        munmap(region, (bank_words + slots * stride) * sizeof(uint32_t));
        bank = NULL;
        return NULL;
    }
    return bank;
}

// A token names a slot and the generation of its current code. Edges are
// hints only. Never link executable addresses or patch a running leaf.
enum { slot_bits = 12 };
_Static_assert((1u << slot_bits) == slots, "update slot token layout");
static uint64_t versions[slots], successors[slots];
static uint64_t generation;
static size_t token_slot(uint64_t token) { return token & (slots-1); }
static bool live(uint64_t token) { return token && versions[token_slot(token)] == token; }
static bool matches(size_t i, const uint32_t *words, size_t count) {
    return tags[i].count == count && !memcmp(tags[i].words, words, count*sizeof(uint32_t));
}

void cartello_forget(void) {
    memset(tags, 0, sizeof(tags));
    memset(replace, 0, sizeof(replace));
    memset(versions, 0, sizeof(versions));
    memset(successors, 0, sizeof(successors));
}

// The dispatcher has already revalidated guest fetch, execution mode and
// deadline. Require byte identity even on a generation-checked edge.
unsigned cartello_leaf(uint64_t *gpr, const uint32_t (*words)[max_guest], size_t count,
                       uint64_t *result, uint64_t *cursor) {
    if (!arena || !words || !result || !cursor || !count || count > max_guest) return 0;
    const uint64_t previous = *cursor;
    if (live(previous)) {
        uint64_t predicted = successors[token_slot(previous)];
        if (live(predicted) && matches(token_slot(predicted), *words, count)) {
            *cursor = predicted;
            *result = ((Leaf)(arena + token_slot(predicted)*stride))(gpr);
            return 3;
        }
    }
    uint32_t key = (uint32_t)count;
    for (size_t i = 0; i < count; i++)
        key = (key ^ (*words)[i]) * 2654435761u;
    unsigned set = key >> 22;
    size_t base = set * ways;
    unsigned status = 2;
    size_t selected = base;
    while (selected < base+ways && !matches(selected,*words,count)) ++selected;
    if (selected == base+ways) {
        if (generation == UINT64_MAX >> slot_bits) {
            cartello_forget();
            generation = 0;
        }
        selected = base + (replace[set]++ % ways);
        slot = selected;
        memcpy(request.words, *words, sizeof(request.words));
        request.count = count;
        tags[slot].count = 0;
        versions[slot] = successors[slot] = 0;
        written = 0;
        if (pthread_jit_write_with_callback_np(publish, &request) || !written) return 0;
        sys_icache_invalidate(arena + slot*stride, written);
        tags[slot] = request;
        versions[slot] = (++generation << slot_bits) | slot;
        status = 1;
    }
    // Publication can evict the predecessor itself.
    *cursor = versions[selected];
    if (live(previous)) successors[token_slot(previous)] = *cursor;
    *result = ((Leaf)(arena + selected*stride))(gpr);
    return status;
}
#else
static int probe_leaf(uint64_t *gpr, unsigned budget, uint64_t *result) {
    if (!arena || !request.count || request.count > budget || request.count > max_guest)
        return 0;
    written = 0;
    if (pthread_jit_write_with_callback_np(publish, &request) || !written) return 0;
    sys_icache_invalidate(arena, written);
    *result = ((Leaf)arena)(gpr);
    return 1;
}

static int execute(uint64_t *gpr, unsigned budget) {
    uint64_t result;
    if (!probe_leaf(gpr, budget, &result) || result > 1) return 0;
    return 1 + (int)result;
}

extern bool cartello_check_loop(bool native);
bool cartello_dispatch_alu(uint64_t *gpr, uint32_t word) {
    request = (struct Request){{word}, 1};
    return execute(gpr, 1) == 1;
}

static uint64_t scalar(unsigned op, uint64_t x, uint16_t k) {
    switch (op) {
        case 9: return (int32_t)((uint32_t)x + (uint32_t)(int16_t)k);
        case 10: return (int64_t)x < (int16_t)k;
        case 11: return x < (uint64_t)(int16_t)k;
        case 12: return x & k;
        case 13: return x | k;
        case 14: return x ^ k;
        case 15: return (int32_t)((uint32_t)k << 16);
        case 25: return x + (uint64_t)(int16_t)k;
        default: return 0;
    }
}

static uint64_t register_op(unsigned f, uint64_t x, uint64_t y, unsigned sa) {
    switch (f) {
        case 0: return (int32_t)((uint32_t)y << sa);
        case 2: return (int32_t)((uint32_t)y >> sa);
        case 3: return (int32_t)((int64_t)y >> sa);
        case 4: return (int32_t)((uint32_t)y << (x & 31));
        case 6: return (int32_t)((uint32_t)y >> (x & 31));
        case 7: return (int32_t)((int64_t)y >> (x & 31));
        case 20: return y << (x & 63);
        case 22: return y >> (x & 63);
        case 23: return (int64_t)y >> (x & 63);
        case 33: return (int32_t)((uint32_t)x + (uint32_t)y);
        case 35: return (int32_t)((uint32_t)x - (uint32_t)y);
        case 36: return x & y;
        case 37: return x | y;
        case 38: return x ^ y;
        case 39: return ~(x | y);
        case 42: return (int64_t)x < (int64_t)y;
        case 43: return x < y;
        case 45: return x + y;
        case 47: return x - y;
        case 56: return y << sa;
        case 58: return y >> sa;
        case 59: return (int64_t)y >> sa;
        case 60: return y << (32 + sa);
        case 62: return y >> (32 + sa);
        case 63: return (int64_t)y >> (32 + sa);
        default: __builtin_trap();
    }
}

// Exercise V at both signed boundaries. The prefix must commit exactly
// once, even if the faulting destination is r0 or aliases an input.
static bool check_exits(void) {
    const uint64_t limits[] = {0, 1, UINT64_MAX, INT32_MAX, (uint64_t)INT32_MIN, INT64_MAX, (uint64_t)INT64_MIN};
    for (size_t i = 0; i < sizeof(limits)/sizeof(*limits); ++i) {
        uint64_t a = limits[i];
        // Indirect target may alias the link. Prefix writes are visible,
        // link writes must wait until after the target has been read.
        uint32_t jumps[] = {0x00200008, 0x00200809, 0x08000000 | (a & 0x3ffffff),
                             0x0c000000 | (a & 0x3ffffff)};
        for (int j=0; j<4; ++j) {
            uint64_t regs[32] = {0, a}, result = 0;
            request = (struct Request){{0x64210001, jumps[j]}, 2};
            uint64_t expected = j < 2 ? a+1 : ((a & 0x3ffffff)<<2);
            if (!probe_leaf(regs, 2, &result) || result != expected || regs[1] != a+1 || regs[31])
                return false;
        }
        for (int b = -1; b <= 1; ++b) {
            uint64_t y = (uint64_t)b;
            unsigned ops[] = {32,34,44,46,8,24};
            for (size_t j = 0; j < sizeof(ops)/sizeof(*ops); ++j) {
                unsigned op = ops[j];
                bool wide = op == 44 || op == 46 || op == 24;
                bool sub = op == 34 || op == 46;
                bool immediate = op == 8 || op == 24;
                __int128 exact = (wide ? (int64_t)a : (int32_t)a);
                exact += sub ? -b : b;
                bool overflow = wide ? (exact < INT64_MIN || exact > INT64_MAX)
                                     : (exact < INT32_MIN || exact > INT32_MAX);
                for (unsigned dest = 0; dest <= 3; ++dest) {
                    uint64_t regs[32] = {0, a, y, 123}, expected[32] = {0, a, y, 123, 1};
                    if (dest && !overflow) expected[dest] = (uint64_t)exact;
                    uint32_t word = immediate ? (op<<26)|(1u<<21)|(dest<<16)|(uint16_t)b
                                              : (1u<<21)|(2u<<16)|(dest<<11)|op;
                    request = (struct Request){{0x24840001, word}, 2};
                    if (execute(regs, 2) != 1 + overflow || memcmp(regs, expected, sizeof(regs))) return false;
                }
            }
            const unsigned prefix = (1u << 21) | (2u << 16);
            const int64_t x = (int64_t)a;
            const struct { uint32_t op; bool test; } conditions[] = {
                {0x10000000|prefix,a == y}, {0x54000000|prefix,a != y},
                {0x18200000,x <= 0}, {0x5c200000,x > 0},
                {0x04300000,x < 0}, {0x04330000,x >= 0},
                {prefix|48,x >= b}, {prefix|49,a >= y}, {prefix|50,x < b},
                {prefix|51,a < y}, {prefix|52,a == y}, {prefix|54,a != y},
                {0x04290000|(uint16_t)b,a >= y}, {0x042b0000|(uint16_t)b,a < y}
            };
            for (size_t j = 0; j < sizeof(conditions)/sizeof(*conditions); ++j) {
                uint64_t regs[32] = {0,a,y}, expected[32] = {0,a,y};
                request = (struct Request){{conditions[j].op},1};
                if (execute(regs,1) != 1 + conditions[j].test || memcmp(regs,expected,sizeof(regs))) return false;
            }
        }
    }
    return true;
}

int check_blocks(void) {
    extern bool cartello_check_kernels(const uint32_t (*)[bank_words]);
    size_t size = (bank_words + max_native) * sizeof(uint32_t);
    void *region = mmap(NULL, size, PROT_READ|PROT_WRITE|PROT_EXEC,
                        MAP_PRIVATE|MAP_ANON|MAP_JIT, -1, 0);
    if (region == MAP_FAILED) {
        // Distinguish an expected entitlement denial from failed translation.
        return scalar(9, 10, 0xffff) == 9 && cartello_check_loop(false) ? 20 : 2;
    }
    if (!install(region) || !cartello_check_kernels((const uint32_t (*)[bank_words])bank)) return 10;
    if (!pthread_jit_write_with_callback_np(initialize, &request)) return 11;
    if (!pthread_jit_write_with_callback_np(publish, NULL)) return 4;
    request = (struct Request){{0x24010009, 0x2422ffff}, 2};
    uint64_t regs[32] = {0};
    if (execute(regs, 1) || regs[1] || !execute(regs, 2) || regs[1] != 9 || regs[2] != 8) return 5;
    request.words[1] = 0xffffffff; // memory access must stay in the scheduler
    if (execute(regs, 2)) return 6;
    unsigned ops[] = {9, 10, 11, 12, 13, 14, 15, 25};
    unsigned funcs[] = {0,2,3,4,6,7,20,22,23,33,35,36,37,38,39,42,43,45,47,56,58,59,60,62,63};
    uint64_t seed = 345;
    for (int round = 0; round < 4096; round++) {
        uint64_t expect[32];
        memcpy(expect, regs, sizeof(expect));
        request.count = (round % max_guest) + 1;
        for (unsigned j = 0; j < request.count; j++) {
            seed = seed * 6364136223846793005ULL + 1;
            unsigned op = ops[(seed >> 16) % 8];
            unsigned rs = op == 15 ? 0 : ((seed >> 32) & 31);
            unsigned rt = (seed >> 40) & 31;
            if (seed >> 63) {
                unsigned f = funcs[(seed >> 16) % (sizeof(funcs)/sizeof(funcs[0]))];
                bool shift = f == 0 || f == 2 || f == 3 || f >= 56;
                if (shift) rs = 0;
                unsigned sa = shift ? (seed >> 8) & 31 : 0;
                unsigned rd = (seed >> 48) & 31;
                request.words[j] = (rs << 21) | (rt << 16) | (rd << 11) | (sa << 6) | f;
                if (rd) expect[rd] = register_op(f, expect[rs], expect[rt], sa);
                continue;
            }
            uint16_t imm = seed;
            request.words[j] = (op << 26) | (rs << 21) | (rt << 16) | imm;
            if (rt) expect[rt] = scalar(op, expect[rs], imm);
        }
        if (execute(regs, request.count) != 1 || memcmp(expect, regs, sizeof(expect))) return 7;
    }
    if (!check_exits()) return 9;
    if (!cartello_check_loop(true)) return 8;
    arena = bank = NULL;
    munmap(region, size);
    puts("4096 arm64 blocks passed, 18432 guest operations, deadline and rejection checked");
    return 0;
}
#endif
