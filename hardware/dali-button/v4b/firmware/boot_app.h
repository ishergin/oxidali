#ifndef DB4B_BOOT_APP_H
#define DB4B_BOOT_APP_H

#include "boot.h"

unsigned boot_choose(BootSlotValid valid, bool *trial);
bool boot_app_on_trial(void);
bool boot_app_confirm(void);
bool boot_app_try_other(void);

#endif
