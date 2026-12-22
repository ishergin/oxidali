#ifndef DB4B_NV_H
#define DB4B_NV_H

#include <stdbool.h>
#include <stdint.h>
#include "button.h"

typedef enum { NV_VARIABLES, NV_SETTINGS, NV_KINDS } NvKind;
typedef enum { NV_CODE_BANK, NV_WRITE_BANK, NV_BANKS } NvBank;
typedef enum { NV_IO_BUSY, NV_IO_DONE, NV_IO_ERROR } NvIo;

enum {
    NV_BANK_WORDS = 768, NV_BOOT_WORDS = 32,
    NV_VARIABLE_SLOTS = 32, NV_VARIABLE_STRIDE = 16, NV_SETTING_SLOTS = 7, NV_SETTING_STRIDE = 32,
    NV_JOURNAL_WORDS = NV_VARIABLE_SLOTS * NV_VARIABLE_STRIDE + NV_SETTING_SLOTS * NV_SETTING_STRIDE,
    NV_RECORD_MAX = BUTTON_SETTING_WORDS + 2,
    NV_COALESCE_US = 30000, NV_POLL_US = 500, NV_START_MV = 5700,
    NV_SAMPLE_MAX_US = 2000, NV_ADC_RESTART_US = 5500, NV_RETRY_US = 100000, NV_ATTEMPTS = 3
};

typedef struct {
    uint32_t wanted[BUTTON_SETTING_WORDS], saved[BUTTON_SETTING_WORDS];
    uint32_t generation, due;
    uint8_t latest, target, failures;
    bool stored, requested, blocked;
} NvJournal;

typedef struct {
    NvJournal journals[NV_KINDS];
    uint32_t staged[NV_RECORD_MAX];
    unsigned step, writes, commits, errors;
    NvKind kind;
    bool available, active, awaiting, supersede;
} NvStore;

bool nv_port_init(void);
uint32_t nv_port_read(NvBank bank, unsigned index);
bool nv_port_begin(unsigned index, uint32_t value);
NvIo nv_port_poll(void);

bool nv_boot(NvStore *n);
const uint32_t *nv_stored(const NvStore *n, NvKind kind);
void nv_request(NvStore *n, NvKind kind, const uint32_t *words, uint32_t now, bool force);
bool nv_pending(const NvStore *n);
bool nv_due(const NvStore *n, uint32_t now);
void nv_service(NvStore *n, uint32_t now, bool permitted);
bool nv_power_ready(bool clock_ok, uint16_t mv, uint32_t age);
#endif
