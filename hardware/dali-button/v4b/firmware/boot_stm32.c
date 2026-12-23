#include "app_hw.h"
#include "boot_app.h"

#define FLASH(offset) REG(UINT32_C(0x40022000), offset)
#define SYSCFG(offset) REG(UINT32_C(0x40010000), offset)
#define IWDG(offset) REG(UINT32_C(0x40003000), offset)

enum {
    MSI_RANGE_2MHZ = 5 << 13, SYSCFG_ENABLE = BIT(0), SYSCFG_CFGR1 = 0, UFB = BIT(3),
    FLASH_ACR = 0, BUFFERS_OFF = BIT(5), SCB_VTOR = 0xe000ed08, BOOT_VECTORS = 16,
    IWDG_KR = 0, IWDG_PR = 4, IWDG_SR = 0x0c, WATCHDOG_START = 0xcccc, WATCHDOG_OPEN = 0x5555,
    WATCHDOG_REFRESH = 0xaaaa, WATCHDOG_DIVIDE_256 = 6, WATCHDOG_UPDATE_POLLS = 2000
};

extern const uint32_t stack_top, ram_code_load[];
extern uint32_t ram_code_start[], ram_code_end[];

void reset(void);

static void stay_safe(void) {
    for (;;) __asm volatile("wfi");
}

__attribute__((section(".vectors"), used))
static const uintptr_t vectors[BOOT_VECTORS] = {
    (uintptr_t)&stack_top, (uintptr_t)reset, [2 ... BOOT_VECTORS - 1] = (uintptr_t)stay_safe
};

static void copy_ram_code(void) {
    const uint32_t *from = ram_code_load;
    for (uint32_t *to = ram_code_start; to < ram_code_end; ++to) *to = *from++;
}

static void set_clock(uint32_t range) {
    RCC(RCC_ICSCR) = (RCC(RCC_ICSCR) & ~(uint32_t)MSI_RANGE_MASK) | range;
    while (!(RCC(RCC_CR) & MSI_READY)) {}
}

static bool slot_valid(unsigned slot) {
    uint32_t address = slot == BOOT_SECOND_SLOT ? BOOT_OTHER_ADDRESS : BOOT_IMAGE_ADDRESS;
    return image_intact((const uint32_t *)(uintptr_t)address);
}

static void start_watchdog(void) {
    IWDG(IWDG_KR) = WATCHDOG_START;
    IWDG(IWDG_KR) = WATCHDOG_OPEN;
    IWDG(IWDG_PR) = WATCHDOG_DIVIDE_256;
    for (unsigned polls = 0; IWDG(IWDG_SR) && polls < WATCHDOG_UPDATE_POLLS; ++polls) {}
    IWDG(IWDG_KR) = WATCHDOG_REFRESH;
}

__attribute__((section(".ram_code"), noinline, noreturn))
static void enter(uint32_t bank_swap) {
    FLASH(FLASH_ACR) = BUFFERS_OFF;
    (void)FLASH(FLASH_ACR);
    SYSCFG(SYSCFG_CFGR1) |= bank_swap;
    (void)SYSCFG(SYSCFG_CFGR1);
    __asm volatile("dsb\n isb" ::: "memory");
    FLASH(FLASH_ACR) = 0;
    REG((uintptr_t)SCB_VTOR, 0) = BOOT_IMAGE_ADDRESS;
    uint32_t stack = REG((uintptr_t)BOOT_IMAGE_ADDRESS, 0), entry = REG((uintptr_t)BOOT_IMAGE_ADDRESS, 4);
    __asm volatile("msr msp, %0\n dsb\n isb\n bx %1" :: "r"(stack), "r"(entry) : "memory");
    __builtin_unreachable();
}

void reset(void) {
    copy_ram_code();
    RCC(RCC_APB2ENR) |= SYSCFG_ENABLE;
    (void)RCC(RCC_APB2ENR);
    set_clock(MSI_RANGE_4MHZ);
    bool trial;
    unsigned slot = boot_choose(slot_valid, &trial);
    if (slot == BOOT_NO_SLOT) stay_safe();
    if (trial) start_watchdog();
    set_clock(MSI_RANGE_2MHZ);
    enter(slot == BOOT_SECOND_SLOT ? UFB : 0);
}
