#ifndef DB4B_APP_BUTTON_H
#define DB4B_APP_BUTTON_H

#include "button_app.h"

#ifndef DB4B_GTIN
#define DB4B_GTIN 0x04, 0x65, 0x2a, 0x10, 0x20, 0x30
#endif

enum { KEY_LINES_IRQ = 7, SERVICE_IRQ = 26 };

void button_hw_start(Board *b, uint32_t now, uint32_t entropy);
uint32_t button_hw_service(Board *b, const AppPower *power, uint32_t next);
void button_hw_pend_service(void);
bool button_hw_storing(void);
bool button_hw_keys_changed(void);
void button_hw_background(void) __attribute__((noreturn));
void key_lines_irq(void);

#endif
