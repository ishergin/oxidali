#include "app_hw.h"
#include "store.h"

enum {
    FIRST_SAMPLE_US = 8000, REFERENCE_PERIOD_US = 1000000, STORE_PERIOD_US = 12000,
    NOMINAL_SENSE = 900, DIPPED_SENSE = 660, VREF_SAMPLE = 1500, VREF_FACTORY = 1650, STORE_DIP_PIN = BIT(0),
    STORE_DIP_MODE = 3
};

static bool dipped;

void reference_init(Reference *r) {
    *r = (Reference){.due = FIRST_SAMPLE_US};
}

void reference_irq(void) {}

void reference_service(Reference *r, uint32_t now) {
    if (!due_at(now, r->due)) return;
    r->last = now;
    r->span = MSI_NOMINAL_SPAN;
    r->due = now + REFERENCE_PERIOD_US;
}

void store_init(StoreAdc *a) {
    *a = (StoreAdc){.due = FIRST_SAMPLE_US};
    GPIOB(PIN_MODE) &= ~(uint32_t)STORE_DIP_MODE;
}

bool store_service(StoreAdc *a, uint32_t now, uint16_t *mv) {
    bool dip = (GPIOB(PIN_IN) & STORE_DIP_PIN) != 0;
    if (dip == dipped && !due_at(now, a->due)) return false;
    dipped = dip;
    *mv = store_mv(dip ? DIPPED_SENSE : NOMINAL_SENSE, VREF_SAMPLE, VREF_FACTORY);
    a->due = now + STORE_PERIOD_US;
    return true;
}
