#include "app_hw.h"
#include <assert.h>
#include <stdio.h>

enum { SENSE = 900, REFERENCE = 1500, STORE_MV = 7978, RUN_US = 100000, PASS_US = 100, BUSY_PASS_US = 3000 };

typedef struct { unsigned readings, zeros; uint32_t first_at; } Run;

static const uint16_t sample[] = {0, SENSE, REFERENCE};

void replay_init(StoreAdc *a);
void replay_conversion(uint32_t now, const uint16_t *sample);
bool replay_service(StoreAdc *a, uint32_t now, const uint16_t *sample, uint16_t *mv);

static bool serve(StoreAdc *adc, uint32_t now, bool stalled, uint16_t *mv) {
    return stalled ? store_service(adc, now, mv) : replay_service(adc, now, sample, mv);
}

static Run measure(uint32_t pass_us, bool stalled) {
    StoreAdc adc;
    Run run = {0};
    replay_init(&adc);
    for (uint32_t now = 0; now < RUN_US; ++now) {
        uint16_t mv = UINT16_MAX;
        if (now % pass_us) {
            if (!stalled) replay_conversion(now, sample);
            continue;
        }
        if (!serve(&adc, now, stalled, &mv)) continue;
        if (!run.readings++) run.first_at = now;
        if (mv) assert(mv == STORE_MV);
        else ++run.zeros;
    }
    return run;
}

int main(void) {
    Run idle = measure(PASS_US, false), busy = measure(BUSY_PASS_US, false), stalled = measure(PASS_US, true);
    assert(idle.readings >= 7 && !idle.zeros);
    assert(busy.readings >= 3 && !busy.zeros);
    assert(stalled.zeros && stalled.zeros == stalled.readings && stalled.first_at < 10000);
    puts("STORE measurement: a busy core delays a reading, a stalled converter gives none");
    return 0;
}
