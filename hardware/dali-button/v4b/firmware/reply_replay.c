#include "app_hw.h"
#include "fast_tx.h"
#include <stdio.h>

static void prepare(FastTx *f) {
    Board b;
    AppClock k;
    board_init(&b, 0, true, 1);
    b.reply_pending = true;
    b.reply = 4;
    clock_init(&k);
    FastTiming t = {clock_ticks(&k, TX_HALF_US), clock_ticks(&k, 2 * TX_HALF_US),
                    clock_ticks(&k, CHECK_US), clock_echo_reference(&k),
                    clock_ticks(&k, EARLY_US), clock_ticks(&k, LATE_US)};
    board_tx_plan(&b, &f->plan);
    fast_tx_load(f, &t);
    fast_tx_begin(f, 0);
}

int main(void) {
    FastTx f = {0};
    unsigned delay;
    if (scanf("%u", &delay) != 1) return 1;
    prepare(&f);
    while (!fast_tx_last(&f)) {
        printf("%u\n", f.at);
        fast_reply_next(&f);
        if (!f.done && delay && !fast_reply_adjust(&f, delay, delay + 150)) return 2;
        if (!fast_tx_fired(&f)) return 3;
    }
    printf("%u\n", f.at);
    return 0;
}
