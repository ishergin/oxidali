#include "app_hw.h"

static uint32_t adc_regs[0x30c / 4], rcc_regs[0x40 / 4];
static uint32_t begin;
static uint16_t held;

enum { ADC_HOLD_US = 157, ADC_RESULT_US = 171 };

#undef REG
#define REG(base, offset) (((base) == UINT32_C(0x40012400) ? adc_regs : rcc_regs)[(offset) / 4])
#define STORE_FACTORY_MV_CODE 1650
#include "app_store.c"

void replay_init(StoreAdc *a) {
    store_init(a);
    for (unsigned i = 0; i < sizeof adc_regs / sizeof *adc_regs; ++i) adc_regs[i] = 0;
    RCC(RCC_APB2ENR) = 0;
}

void replay_conversion(uint32_t now, const uint16_t *sample) {
    if (ADC(A_CR) & A_STOP) ADC(A_CR) &= ~(A_STOP | A_START);
    if (ADC(A_CR) & A_DISABLE) ADC(A_CR) &= ~(A_DISABLE | A_EN);
    if (ADC(A_CR) & A_CAL) ADC(A_CR) &= ~(uint32_t)A_CAL;
    if (ADC(A_CR) & A_EN) ADC(A_ISR) |= A_READY;
    if (!(ADC(A_CR) & A_START)) return;
    if (now - begin == ADC_HOLD_US) held = sample[ADC(A_CHSEL) == A_STORE ? 1 : 2];
    if (now - begin >= ADC_RESULT_US) {
        ADC(A_DR) = held;
        ADC(A_CR) &= ~(uint32_t)A_START;
        ADC(A_ISR) |= A_EOC;
    }
}

bool replay_service(StoreAdc *a, uint32_t now, const uint16_t *sample, uint16_t *mv) {
    replay_conversion(now, sample);
    bool converting = (ADC(A_CR) & A_START) != 0;
    bool ready = store_service(a, now, mv);
    if (!converting && (ADC(A_CR) & A_START)) {
        begin = now;
        ADC(A_ISR) &= ~(uint32_t)A_EOC;
    }
    return ready;
}
