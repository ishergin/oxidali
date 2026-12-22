#ifndef BUTTON_SIM_SHIM_H
#define BUTTON_SIM_SHIM_H

#include <stdint.h>

const void *sim_memory(uint32_t address);

#define BOOT_RECORDS_AT(address) ((const BootRecord *)sim_memory(address))

#endif
