#ifndef DB4B_NFC_PORT_H
#define DB4B_NFC_PORT_H

#include "nfc_bus.h"

enum { NFC_SYSTEM_AREA = 0x8000 };

bool nfc_bus_event(void);

#endif
