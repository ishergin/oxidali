#ifndef DB4B_STORE_H
#define DB4B_STORE_H

#include "wire.h"

enum { STORE_FRESH_US = 20000, STORE_TX_STOP_MV = 4950, STORE_TX_START_MV = 6000,
       STORE_TX_RETRY_MV = 7200, STORE_RECHARGE_US = 250000,
       STORE_TX_OV_STOP_MV = 21500, STORE_TX_OV_START_MV = 21000 };

uint16_t store_mv(unsigned sense, unsigned ref, unsigned factory);
bool store_apply(Board *b, bool clock_ok, uint16_t mv, uint32_t age, uint32_t now);
bool store_ready(TxState state, uint16_t mv, uint32_t age);

#endif
