#ifndef DB4B_BOOT_STORE_H
#define DB4B_BOOT_STORE_H

#include "boot.h"

BootState boot_stored(void);
bool boot_store(BootState next);

#endif
