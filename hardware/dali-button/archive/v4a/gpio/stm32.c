#include <stdint.h>
#define REG(a) (*(volatile uint32_t *)(a))
#define TICK REG(0x40000024)
#define TX REG(0x50000018)
#define KEYS REG(0x50000410)
#define RX REG(0x50000010)
#define OUT REG(0x20004000)
void reset(void);
__attribute__((section(".vectors"))) const uintptr_t vectors[] = {0x20004ff0, (uintptr_t)reset};

static void wait_until(uint32_t t) {
    while ((int16_t)(TICK-t)<0) {}
}

static void record(unsigned i) {
    unsigned state = (RX >> 1) & 1;
    REG(0x20004100 + 4*i) = (TICK & 0xffff) | (state << 16);
}

static void send(unsigned key) {
    uint32_t data = 0x1008002u | (key << 10);
    uint32_t end = TICK;
    for (unsigned i = 0; i < 50; ++i) {
        unsigned high = (data >> (24-i/2)) & 1;
        TX = (high ^ (i & 1)) ? 2 : 0x20000;
        record(i);
        end += (high ^ (i & 1)) ? 416 : 417;
        wait_until(end);
    }
    TX = 0x20000;
    record(50);
}

static void listen(void) {
    uint16_t start = TICK;
    while (RX & 1) {
        if ((uint16_t)(TICK-start) >= 18000) return;
    }
    uint32_t t = TICK+208;
    unsigned data=0;
    for (unsigned i=0; i<17; ++i) {
        wait_until(t);
        unsigned a = RX & 1;
        wait_until(t+417);
        unsigned b = RX & 1;
        if (a==b) {
            OUT = 0xbad00000 | i;
            return;
        }
        data=(data<<1)|b;
        t+=834;
    }
    OUT=data;
}

void reset(void) {
    REG(0x40021038)=1;
    REG(0x4002102c)=3;
    REG(0x50000000)=0xebfffff4;
    REG(0x50000400)=0x00ffffff;
    REG(0x5000040c)=0x55000000;
    REG(0x4000002c)=0xffff; REG(0x40000028)=9; REG(0x40000014)=1;
    REG(0x40000000)=1;
    TX=0x20000;
    for (;;) {
        unsigned k=0;
        while ((KEYS & 0xf000)==0xf000) {}
        while (k<4 && (KEYS & (1u<<(12+k)))) ++k;
        wait_until(TICK+5000);
        if (k==4 || (KEYS & (1u<<(12+k)))) continue;
        while (!(KEYS & (1u<<(12+k)))) {}
        wait_until(TICK+5000);
        if (KEYS & (1u<<(12+k))) send(k);
        listen();
    }
}
