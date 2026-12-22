#include "app_hw.h"
#include "boot.h"
#include "flash_port.h"

#define FLASH(offset) REG(UINT32_C(0x40022000), offset)
#define SYSCFG(offset) REG(UINT32_C(0x40010000), offset)

enum {
    FLASH_PECR = 0x04, FLASH_PEKEYR = 0x0c, FLASH_PRGKEYR = 0x10, FLASH_SR = 0x18,
    PELOCK = BIT(0), PRGLOCK = BIT(1), OPTLOCK = BIT(2), PROG = BIT(3), ERASE = BIT(9), FPRG = BIT(10),
    LOCKED = PELOCK | PRGLOCK | OPTLOCK, BSY = BIT(0), EOP = BIT(1),
    ERRORS = BIT(8) | BIT(9) | BIT(10) | BIT(11) | BIT(13) | BIT(16) | BIT(17),
    FLASH_PEKEY1 = UINT32_C(0x89abcdef), FLASH_PEKEY2 = UINT32_C(0x02030405),
    FLASH_PRGKEY1 = UINT32_C(0x8c9daebf), FLASH_PRGKEY2 = UINT32_C(0x13141516),
    SYSCFG_ENABLE = BIT(0), SYSCFG_CFGR1 = 0, UFB = BIT(3),
    HALF_PAGE_WORDS = IMAGE_PAGE_BYTES / 8, HALF_PAGES = 2
};

#ifdef __arm__
enum { LOADER_WORDS = 3 };

__attribute__((naked, noinline, aligned(4)))
static void half_loader(volatile uint32_t *to, const uint32_t *from, uint32_t words) {
    __asm volatile(
        "1: ldmia r1!, {r3}\n"
        "   stmia r0!, {r3}\n"
        "   subs r2, #1\n"
        "   bne 1b\n"
        "   bx lr\n"
        "   nop\n");
}

static void load_half(volatile uint32_t *to, const uint32_t *from) {
    static uint32_t loader[LOADER_WORDS];
    const uint32_t *code = (const uint32_t *)((uintptr_t)half_loader & ~(uintptr_t)1);
    for (unsigned at = 0; at < LOADER_WORDS; ++at) loader[at] = code[at];
    void (*load)(volatile uint32_t *, const uint32_t *, uint32_t) =
        (void (*)(volatile uint32_t *, const uint32_t *, uint32_t))((uintptr_t)loader | 1);
    uint32_t masked;
    __asm volatile("mrs %0, primask\n cpsid i\n dsb\n isb" : "=r"(masked) :: "memory");
    load(to, from, HALF_PAGE_WORDS);
    __asm volatile("msr primask, %0" :: "r"(masked) : "memory");
}
#endif

static bool idle_and_locked(void) {
    return !(FLASH(FLASH_SR) & BSY) && (FLASH(FLASH_PECR) & PELOCK);
}

static void lock(void) {
    FLASH(FLASH_PECR) = LOCKED;
}

static void open_control(void) {
    FLASH(FLASH_PEKEYR) = FLASH_PEKEY1;
    FLASH(FLASH_PEKEYR) = FLASH_PEKEY2;
}

static bool begin(uint32_t control) {
    if (FLASH(FLASH_PECR) & (LOCKED & ~control)) {
        lock();
        return false;
    }
    FLASH(FLASH_PECR) = control;
    FLASH(FLASH_SR) = ERRORS | EOP;
    return true;
}

static bool begin_program(uint32_t operation) {
    if (!idle_and_locked()) return false;
    open_control();
    FLASH(FLASH_PRGKEYR) = FLASH_PRGKEY1;
    FLASH(FLASH_PRGKEYR) = FLASH_PRGKEY2;
    return begin(OPTLOCK | PROG | operation);
}

static volatile uint32_t *page_words(uint32_t page) {
    return &REG((uintptr_t)BOOT_OTHER_ADDRESS, page * IMAGE_PAGE_BYTES);
}

bool flash_begin_erase(uint32_t page) {
    if (page >= IMAGE_SLOT_PAGES || !begin_program(ERASE)) return false;
    *page_words(page) = 0;
    return true;
}

bool flash_begin_half(uint32_t page, unsigned half, const uint32_t *words) {
    if (page >= IMAGE_SLOT_PAGES || half >= HALF_PAGES || !begin_program(FPRG)) return false;
    load_half(page_words(page) + half * HALF_PAGE_WORDS, words);
    return true;
}

bool flash_begin_state(unsigned index, uint32_t value) {
    if (index >= BOOT_STATE_WORDS || !idle_and_locked()) return false;
    open_control();
    if (!begin(PRGLOCK | OPTLOCK)) return false;
    REG((uintptr_t)BOOT_STATE_HIGH_ADDRESS, index * sizeof(uint32_t)) = value;
    return true;
}

FlashIo flash_poll(void) {
    uint32_t status = FLASH(FLASH_SR);
    if (status & BSY) return FLASH_BUSY;
    lock();
    FLASH(FLASH_SR) = ERRORS | EOP;
    return (status & (ERRORS | EOP)) == EOP ? FLASH_DONE : FLASH_ERROR;
}

bool flash_page_matches(uint32_t page, const uint32_t *words) {
    if (page >= IMAGE_SLOT_PAGES) return false;
    const volatile uint32_t *written = page_words(page);
    for (unsigned at = 0; at < HALF_PAGES * HALF_PAGE_WORDS; ++at)
        if (written[at] != words[at]) return false;
    return true;
}

unsigned flash_running_slot(void) {
    RCC(RCC_APB2ENR) |= SYSCFG_ENABLE;
    (void)RCC(RCC_APB2ENR);
    return SYSCFG(SYSCFG_CFGR1) & UFB ? BOOT_SECOND_SLOT : BOOT_FIRST_SLOT;
}
