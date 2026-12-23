#include "app_hw.h"
#include "store.h"

#define ADC(offset) REG(UINT32_C(0x40012400), offset)

enum {
    ADC_ENABLE_CLOCK = BIT(9), ADC_RESET = 0x24, A_ISR = 0, A_CR = 8, A_CFGR2 = 0x10, A_SMPR = 0x14,
    A_CHSEL = 0x28, A_DR = 0x40, A_COMMON = 0x308,
    A_READY = BIT(0), A_EOC = BIT(2), A_START = BIT(2), A_EN = BIT(0), A_DISABLE = BIT(1),
    A_STOP = BIT(4), A_REG_ENABLE = BIT(28), A_CAL = BIT(31), A_VREF_ENABLE = BIT(22),
    A_PCLK_DIV4 = BIT(31), A_LOW_FREQUENCY = BIT(25), A_LONG_SAMPLE = 7, A_STORE = BIT(2), A_VREF = BIT(17),
    A_REG_READY_US = 40, A_VREF_READY_US = 3200, A_POLL_US = 100,
    A_PERIOD_US = 9000, A_CADENCE_US = 11000, A_TIMEOUT_US = 5500,
    A_RESET_US = A_TIMEOUT_US + 500, FACTORY_REF = 0x1ff80078
};

#ifndef STORE_FACTORY_MV_CODE
#define STORE_FACTORY_MV_CODE (*(const uint16_t *)(uintptr_t)FACTORY_REF)
#endif

void store_init(StoreAdc *a) {
    *a = (StoreAdc){0};
}

static void start_adc(StoreAdc *a, uint32_t now) {
    RCC(RCC_APB2ENR) |= ADC_ENABLE_CLOCK;
    (void)RCC(RCC_APB2ENR);
    ADC(A_CFGR2) = A_PCLK_DIV4;
    ADC(A_SMPR) = A_LONG_SAMPLE;
    ADC(A_CR) |= A_REG_ENABLE;
    ADC(A_COMMON) |= A_LOW_FREQUENCY | A_VREF_ENABLE;
    a->phase = 1;
    a->start = now;
    a->due = now + A_REG_READY_US;
}

static void stop_adc(StoreAdc *a, uint32_t now) {
    if (ADC(A_CR) & A_START) ADC(A_CR) |= A_STOP;
    a->phase = 7;
    a->due = now + A_POLL_US;
}

static void convert(unsigned channel) {
    ADC(A_ISR) = A_EOC;
    ADC(A_CHSEL) = channel;
    ADC(A_CR) |= A_START;
}

static bool adc_phase(StoreAdc *a, uint32_t now, uint16_t *mv) {
    switch (a->phase) {
    case 0: start_adc(a, now); return false;
    case 1: ADC(A_CR) |= A_CAL; break;
    case 2:
        if (ADC(A_CR) & A_CAL) return false;
        ADC(A_ISR) = A_READY;
        ADC(A_CR) |= A_EN;
        a->due = a->start + A_VREF_READY_US;
        break;
    case 3:
        if (!(ADC(A_ISR) & A_READY)) return false;
        convert(A_STORE);
        break;
    case 4:
        if (!(ADC(A_ISR) & A_EOC)) return false;
        a->rail = ADC(A_DR);
        convert(A_VREF);
        break;
    case 5:
        if (!(ADC(A_ISR) & A_EOC)) return false;
        *mv = store_mv(a->rail, ADC(A_DR), STORE_FACTORY_MV_CODE);
        stop_adc(a, now);
        return true;
    case 7:
        if (now - a->moved >= A_RESET_US) {
            RCC(ADC_RESET) |= ADC_ENABLE_CLOCK;
            RCC(ADC_RESET) &= ~(uint32_t)ADC_ENABLE_CLOCK;
        }
        if (ADC(A_CR) & (A_START | A_CAL)) return false;
        if (ADC(A_CR) & A_EN) {
            ADC(A_CR) |= A_DISABLE;
            return false;
        }
        ADC(A_COMMON) &= ~(uint32_t)(A_LOW_FREQUENCY | A_VREF_ENABLE);
        ADC(A_CR) &= ~(uint32_t)A_REG_ENABLE;
        RCC(RCC_APB2ENR) &= ~(uint32_t)ADC_ENABLE_CLOCK;
        a->phase = 0;
        a->due = DB4B_DEVICE_PROFILE ? a->start + A_CADENCE_US : now + A_PERIOD_US;
        return false;
    }
    ++a->phase;
    return false;
}

bool store_service(StoreAdc *a, uint32_t now, uint16_t *mv) {
    if (!due_at(now, a->due)) return false;
    a->due = now + A_POLL_US;
    unsigned phase = a->phase;
    bool measured = adc_phase(a, now, mv);
    if (a->phase != phase) a->moved = now;
    if (measured || !a->phase || a->phase == 7 || now - a->moved < A_TIMEOUT_US) return measured;
    *mv = 0;
    stop_adc(a, now);
    a->moved = now;
    return true;
}
