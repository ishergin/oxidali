#ifndef DB4B_WIRE_H
#define DB4B_WIRE_H

#include <stdbool.h>
#include <stdint.h>

#ifndef DB4B_DEVICE_PROFILE
#define DB4B_DEVICE_PROFILE 0
#endif
#if DB4B_DEVICE_PROFILE
#include "button.h"
#endif

enum { WIRE_STEP_US = 8, RX_STOP_US = 2400, KEY_COUNT = 4, QUEUE_SIZE = 8 };
enum { TX_HALF_US = 417, CHECK_US = 64, ECHO_REFERENCE_US = 32, EARLY_US = 3, LATE_US = 26,
       START_AND_DATA_BITS = 25, TX_HALVES = START_AND_DATA_BITS * 2, TX_PLAN_EDGES = TX_HALVES + 1 };

typedef enum { TX_IDLE, TX_BITS, TX_STOP, TX_BREAK, TX_RELEASE, TX_RECOVERY, TX_ARM, TX_VERIFY, TX_RECHARGE,
               TX_VIOLATE, TX_ANSWER } TxState;
typedef struct { uint32_t data; unsigned bits; } Frame;

typedef struct {
    uint32_t changed, bits;
    Frame last;
    unsigned count, errors;
    bool active, middle, own;
#if DB4B_DEVICE_PROFILE
    uint32_t start;
#endif
} Receiver;

typedef struct {
    uint32_t changed, pressed;
    bool raw, stable, armed, started, sampled;
} Key;

typedef struct {
    uint32_t frame, due, check_at, settle;
    unsigned half, attempts, sent, collisions, yielded, recovered, faults, dropped;
    TxState state;
    int release_us;
    bool first_echo;
} Transmitter;

typedef struct {
    uint8_t halves[TX_PLAN_EDGES], half_after[TX_PLAN_EDGES];
    unsigned count;
} TxPlan;

typedef struct {
    Receiver rx;
    Transmitter tx;
    Key keys[KEY_COUNT];
    uint8_t queue[QUEUE_SIZE];
    unsigned head, pending, frames, power_losses;
    uint32_t raw_at, edge_at, edge_width, random;
    bool drive, raw, high, power_lost, calibrated, supply_good;
#if DB4B_DEVICE_PROFILE
    ButtonCore core;
    ButtonTransmit next;
    uint32_t reply_at, reply_until, quiet_until;
    int32_t reply, answer;
    unsigned replies, replies_dropped;
    bool has_next, reply_pending, replying, answered, quiet, failed, heard_itself;
    volatile bool persistence_busy;
#endif
} Board;

void board_init(Board *board, uint32_t now, bool calibrated, uint32_t seed);
void board_step(Board *board, uint32_t now, bool high, unsigned pressed_keys);
void board_rx_edge(Board *board, uint32_t at, bool high);
void board_rx_idle(Board *board, uint32_t now);
bool board_reconcile_level(Board *board, uint32_t now, bool raw_high);
void board_defer_retry(Board *b, uint32_t until);
void board_supply(Board *board, bool calibrated, bool supply_good);
void board_keys(Board *board, uint32_t now, unsigned pressed);
void board_run(Board *board, uint32_t now, bool raw_high);
uint32_t board_deadline(const Board *board, uint32_t now);
bool board_tx_compare(const Board *board, uint32_t *when, bool *low);
void board_compare_done(Board *board, uint32_t when);
void board_missed_edge(Board *board, uint32_t now, bool high);
void board_tx_plan(const Board *board, TxPlan *plan);
#if DB4B_DEVICE_PROFILE
bool board_has_work(const Board *b);
bool board_transmitting(const Board *b);
bool board_line_free(const Board *b, uint32_t now);
uint32_t board_plan_frame(const Board *b);
void board_rx_adopt(Board *b, unsigned half, uint32_t start);
#endif
void board_echo_sync(Board *board, uint32_t at, uint32_t width, bool high);
void board_tx_sync(Board *board, unsigned half, uint32_t transition_at, uint32_t next_at, bool low);

#endif
