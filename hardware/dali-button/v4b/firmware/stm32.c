#include "wire.h"

#define BIT(n) (UINT32_C(1) << (n))
#define REG(base, offset) (*(volatile uint32_t *)((base) + (offset)))
#define RCC(offset) REG(UINT32_C(0x40021000), offset)
#define PWR(offset) REG(UINT32_C(0x40007000), offset)
#define GPIOA(offset) REG(UINT32_C(0x50000000), offset)
#define GPIOB(offset) REG(UINT32_C(0x50000400), offset)
#define TIM2(offset) REG(UINT32_C(0x40000000), offset)
#define TIM21(offset) REG(UINT32_C(0x40010800), offset)
#define UID(offset) REG(UINT32_C(0x1FF80050), offset)

enum {
    RCC_CR = 0, RCC_CFGR = 0x0c, RCC_IOPENR = 0x2c, RCC_APB2ENR = 0x34,
    RCC_APB1ENR = 0x38, RCC_CSR = 0x50, PWR_CR = 0,
    HSI_ON = BIT(0), HSI_READY = BIT(2), PLL_ON = BIT(24), PLL_READY = BIT(25),
    PLL_MASK = BIT(16) | (0x0f << 18) | (3 << 22), PLL_HSI_MUL3_DIV2 = BIT(22),
    SW_MASK = 3, SW_PLL = 3,
    SWS_MASK = 3 << 2, SWS_PLL = 3 << 2, PWREN = BIT(28), DBP = BIT(8),
    LSE_ON = BIT(8), LSE_READY = BIT(9), LSE_DRIVE_HIGH = 3 << 11,
    MODER = 0, OTYPER = 4, PUPDR = 0x0c, IDR = 0x10, BSRR = 0x18,
    GPIOA_ENABLE = BIT(0), GPIOB_ENABLE = BIT(1), KEY_PIN = 12,
    KEY_BITS = 0xf, KEY_MODES = 0xffu << (KEY_PIN * 2), KEY_PULLUPS = 0x55u << (KEY_PIN * 2),
    RX_PIN = BIT(0), TX_PIN = BIT(1), TX_MODE = BIT(2), PA1_CLEAR = TX_PIN << 16,
    CR1 = 0, SR = 0x10, CCMR1 = 0x18, CCER = 0x20, CNT = 0x24, ARR = 0x2c,
    CCR1 = 0x34, TIM_OR = 0x50, CEN = 1, CC1IF = BIT(1), CC1E = 1,
    IC1_TI1_DIV8 = 0x0d, TIM21_LSE_TI1 = 4 << 2,
    SYSCLK_HZ = 24000000, LSE_START_TICKS = 5 * SYSCLK_HZ, CAL_TICKS = SYSCLK_HZ / 50,
    CAL_INTERVALS = 8, CAL_MIN = 42000, CAL_MAX = 51000, CAL_Q16_RATIO = 68719,
    TIME_FRAC_BITS = 8, TIME_FRAC_MASK = (1 << TIME_FRAC_BITS) - 1,
    NOMINAL_Q8 = SYSCLK_HZ / 1000000 * WIRE_STEP_US << TIME_FRAC_BITS,
    LATE_LIMIT = SYSCLK_HZ / 1000000 * 3, TIMER_ENABLE = 1,
    FLASH_CONTROL = 0x40022000, FLASH_LATENCY = 1, VOS_MASK = 3 << 11, VOS_RANGE1 = 1 << 11,
    PWR_CSR = 4, VOS_BUSY = BIT(4)
};

Board db4b;
volatile uint32_t timing_faults, calibration_q8;

void reset(void);
void clear_bss(void);
extern const uint32_t stack_top;

static void fail_safe(void) {
    GPIOA(BSRR) = PA1_CLEAR;
    GPIOA(MODER) &= ~(uint32_t)TX_MODE;
    for (;;) __asm volatile("wfi");
}

__attribute__((section(".vectors"), used))
const uintptr_t vectors[48] = {
    (uintptr_t)&stack_top, (uintptr_t)reset, [2 ... 47] = (uintptr_t)fail_safe
};

static void gpio_setup(void) {
    RCC(RCC_IOPENR) |= GPIOA_ENABLE | GPIOB_ENABLE;
    (void)RCC(RCC_IOPENR);
    GPIOA(BSRR) = PA1_CLEAR;
    GPIOA(OTYPER) &= ~(uint32_t)TX_PIN;
    GPIOA(PUPDR) &= ~UINT32_C(0x0f);
    GPIOA(MODER) = (GPIOA(MODER) & ~UINT32_C(0x0f)) | TX_MODE;
    GPIOB(PUPDR) = (GPIOB(PUPDR) & ~(uint32_t)KEY_MODES) | KEY_PULLUPS;
    GPIOB(MODER) &= ~(uint32_t)KEY_MODES;
}

static void timers_setup(void) {
    RCC(RCC_APB1ENR) |= PWREN | TIMER_ENABLE;
    RCC(RCC_APB2ENR) |= BIT(2);
    (void)RCC(RCC_APB1ENR);
    PWR(PWR_CR) = (PWR(PWR_CR) & ~(uint32_t)VOS_MASK) | VOS_RANGE1;
    while (PWR(PWR_CSR) & VOS_BUSY) {}
    REG((uintptr_t)FLASH_CONTROL, 0) |= FLASH_LATENCY;
    while (!(REG((uintptr_t)FLASH_CONTROL, 0) & FLASH_LATENCY)) {}
    RCC(RCC_CR) |= HSI_ON;
    while (!(RCC(RCC_CR) & HSI_READY)) {}
    RCC(RCC_CFGR) = (RCC(RCC_CFGR) & ~(uint32_t)PLL_MASK) | PLL_HSI_MUL3_DIV2;
    RCC(RCC_CR) |= PLL_ON;
    while (!(RCC(RCC_CR) & PLL_READY)) {}
    RCC(RCC_CFGR) = (RCC(RCC_CFGR) & ~(uint32_t)SW_MASK) | SW_PLL;
    while ((RCC(RCC_CFGR) & SWS_MASK) != SWS_PLL) {}
    TIM2(ARR) = UINT16_MAX;
    TIM2(CR1) = CEN;
}

static bool start_lse(void) {
    PWR(PWR_CR) |= DBP;
    while (!(PWR(PWR_CR) & DBP)) {}
    RCC(RCC_CSR) |= LSE_DRIVE_HIGH;
    RCC(RCC_CSR) |= LSE_ON;
    uint16_t last = TIM2(CNT);
    uint32_t total = 0;
    while (!(RCC(RCC_CSR) & LSE_READY) && total < LSE_START_TICKS) {
        uint16_t next = TIM2(CNT);
        total += (uint16_t)(next - last);
        last = next;
    }
    PWR(PWR_CR) &= ~(uint32_t)DBP;
    return (RCC(RCC_CSR) & LSE_READY) != 0;
}

static bool read_capture(uint16_t *value) {
    uint16_t last = TIM2(CNT);
    uint32_t total = 0;
    while (!(TIM21(SR) & CC1IF) && total < CAL_TICKS) {
        uint16_t next = TIM2(CNT);
        total += (uint16_t)(next - last);
        last = next;
    }
    if (!(TIM21(SR) & CC1IF)) return false;
    *value = TIM21(CCR1);
    return true;
}

static uint32_t measure_clock(void) {
    if (!start_lse()) return 0;
    TIM21(TIM_OR) = TIM21_LSE_TI1;
    TIM21(CCMR1) = IC1_TI1_DIV8;
    TIM21(ARR) = UINT16_MAX;
    TIM21(SR) = 0;
    TIM21(CCER) = CC1E;
    TIM21(CR1) = CEN;
    uint16_t first, last;
    bool ok = read_capture(&first);
    for (unsigned i = 0; i < CAL_INTERVALS && ok; ++i) ok = read_capture(&last);
    TIM21(CR1) = 0;
    if (!ok) return 0;
    uint16_t span = last - first;
    if (span < CAL_MIN || span > CAL_MAX) return 0;
    return (span * (uint32_t)CAL_Q16_RATIO + (1u << 15)) >> 16;
}

static void run(uint32_t period, uint32_t uid) {
    uint16_t due = TIM2(CNT);
    uint32_t fraction = 0, now = 0;
    for (;;) {
        fraction += period;
        due += fraction >> TIME_FRAC_BITS;
        fraction &= TIME_FRAC_MASK;
        int16_t late;
        do { late = (uint16_t)TIM2(CNT) - due; } while (late < 0);
        now += WIRE_STEP_US;
        if (late > (int16_t)LATE_LIMIT) {
            GPIOA(BSRR) = PA1_CLEAR;
            ++timing_faults;
            board_init(&db4b, now, false, uid);
            due = TIM2(CNT);
        }
        bool high = (GPIOA(IDR) & RX_PIN) != 0;
        unsigned keys = (~GPIOB(IDR) >> KEY_PIN) & KEY_BITS;
        bool old = db4b.drive;
        board_step(&db4b, now, high, keys);
        if (db4b.drive != old) GPIOA(BSRR) = db4b.drive ? TX_PIN : PA1_CLEAR;
    }
}

void reset(void) {
    clear_bss();
    gpio_setup();
    timing_faults = 0;
    timers_setup();
    calibration_q8 = measure_clock();
    uint32_t uid = UID(0) ^ (UID(4) << 7) ^ (UID(0x14) << 17);
    uint32_t measured = calibration_q8;
    board_init(&db4b, 0, measured != 0, uid);
    run(measured ? measured : NOMINAL_Q8, uid);
}
