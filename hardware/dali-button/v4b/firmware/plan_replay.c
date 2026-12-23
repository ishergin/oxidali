#include "app_hw.h"
#include "fast_tx.h"
#include <stdio.h>

int main(void) {
    Board b;
    board_init(&b, 0, true, 1);
    AppClock k;
    clock_init(&k);
    FastTiming timing = {clock_ticks(&k, TX_HALF_US), clock_ticks(&k, 2 * TX_HALF_US),
                         clock_ticks(&k, CHECK_US), clock_echo_reference(&k),
                         clock_ticks(&k, EARLY_US), clock_ticks(&k, LATE_US)};
    FastTx f = {0};
    board_tx_plan(&b, &f.plan);
    fast_tx_load(&f, &timing);
    fast_tx_begin(&f, 0);
    unsigned time = 0;
    for (;;) {
        unsigned delay;
        printf("%u\n", time);
        if (scanf("%u", &delay) != 1 || delay > f.window) return 1;
        if (!fast_tx_echo(&f, (uint16_t)(f.at + delay))) return 2;
        if (fast_tx_last(&f)) return 0;
        time += (uint16_t)(f.next - f.at);
        if (!fast_tx_fired(&f)) return 3;
    }
}
