#include "app_hw.h"
#include "store.h"

void reference_init(Reference *r) {
    *r = (Reference){.due = 8000};
}

void reference_irq(void) {}

void reference_service(Reference *r, uint32_t now) {
    if (!due_at(now, r->due)) return;
    r->last = now;
    r->span = 4096;
    r->due = now + 1000000;
}

void store_init(StoreAdc *a) {
    *a = (StoreAdc){.due = 8000};
}

bool store_service(StoreAdc *a, uint32_t now, uint16_t *mv) {
    if (!due_at(now, a->due)) return false;
    *mv = store_mv(900, 1500, 1650);
    a->due = now + 12000;
    return true;
}
