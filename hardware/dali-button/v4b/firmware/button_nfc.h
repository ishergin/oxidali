#ifndef DB4B_BUTTON_NFC_H
#define DB4B_BUTTON_NFC_H

#include "button_app.h"

uint32_t button_nfc_service(ButtonApp *app, Board *b, const AppPower *power, uint32_t next);
uint32_t app_port_now(void);

#endif
