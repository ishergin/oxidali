#include "app_hw.h"

#define SLED(nops) __asm volatile(".rept " #nops "\n nop\n .endr")

volatile uint32_t db4b_speed[2];
void reset(void);
void clear_bss(void);
extern const uint32_t stack_top;

__attribute__((section(".vectors"), used))
const uintptr_t vectors[2] = {(uintptr_t)&stack_top, (uintptr_t)reset};

__attribute__((noinline)) static void short_sled(void) { SLED(1000); }
__attribute__((noinline)) static void long_sled(void) { SLED(2000); }

static uint16_t timed(void (*sled)(void)) {
    uint16_t before = TIMER(CNT);
    sled();
    return (uint16_t)(TIMER(CNT) - before);
}

void reset(void) {
    clear_bss();
    RCC(RCC_APB1ENR) |= TIM2_ENABLE;
    (void)RCC(RCC_APB1ENR);
    TIMER(ARR) = UINT16_MAX;
    TIMER(CR1) = CEN;
    db4b_speed[0] = timed(short_sled);
    db4b_speed[1] = timed(long_sled);
    for (;;) {}
}
