#ifndef DB4B_CAPTURE_H
#define DB4B_CAPTURE_H

#include "wire.h"

enum { CAPTURE_COUNT = 32, CAPTURE_STOP_TICKS = (RX_STOP_US * 16384 + 15624) / 15625 };

typedef struct { uint32_t at_us; Frame frame; } CaptureRecord;

typedef struct {
    Board board;
    CaptureRecord history[CAPTURE_COUNT];
    uint32_t written, overwritten, overruns;
    uint32_t ticks, micros, remainder;
} Listener;

void listener_init(Listener *listener, bool initial_high);
void listener_record(Listener *listener, unsigned prior_frames, uint32_t at_us);
void listener_edge(Listener *listener, uint32_t ticks, bool high);
void listener_idle(Listener *listener, uint32_t ticks);
void listener_overrun(Listener *listener, uint32_t ticks, bool high);

#endif
