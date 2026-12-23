#include "store.h"

enum {
    ADC_FULL = 4095, VREF_FACTORY_VDDA_MV = 3000, DIVIDER_FACTOR = 11,
    VDDA_MIN_MV = 2800, VDDA_MAX_MV = 3550, STORE_MAX_MV = 33000
};

uint16_t store_mv(unsigned sense, unsigned ref, unsigned factory) {
    if (!ref || ref >= ADC_FULL || !factory || factory >= ADC_FULL || sense >= ADC_FULL) return 0;
    unsigned vdda = (VREF_FACTORY_VDDA_MV * factory + ref / 2u) / ref;
    if (vdda < VDDA_MIN_MV || vdda > VDDA_MAX_MV) return 0;
    unsigned mv = (sense * DIVIDER_FACTOR * vdda + ADC_FULL / 2u) / ADC_FULL;
    return mv <= STORE_MAX_MV ? mv : 0;
}

bool store_ready(TxState state, uint16_t mv, uint32_t age) {
    bool active = state == TX_BITS || state == TX_STOP || state == TX_BREAK
               || state == TX_RELEASE || state == TX_VERIFY;
    unsigned minimum = active ? STORE_TX_STOP_MV : STORE_TX_START_MV;
    if (state == TX_RECOVERY) minimum = STORE_TX_RETRY_MV;
    unsigned maximum = active ? STORE_TX_OV_STOP_MV : STORE_TX_OV_START_MV;
    return age < STORE_FRESH_US && mv >= minimum && mv < maximum;
}

bool store_apply(Board *b, bool clock_ok, uint16_t mv, uint32_t age, uint32_t now) {
    bool ready = store_ready(b->tx.state, mv, age);
    bool can_wait = clock_ok && store_ready(TX_BITS, mv, age) && mv < STORE_TX_OV_START_MV;
    if (can_wait && b->tx.state == TX_RECOVERY && !ready)
        board_defer_retry(b, now + STORE_RECHARGE_US);
    if (b->tx.state == TX_RECHARGE) {
        uint32_t elapsed = now - (b->tx.due - STORE_RECHARGE_US);
        if (can_wait && elapsed < STORE_RECHARGE_US && (!ready || age >= elapsed)) return false;
        ready = ready && elapsed < STORE_RECHARGE_US;
        b->tx.state = TX_IDLE;
    }
    board_supply(b, clock_ok, ready);
    return ready;
}
