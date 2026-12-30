// What Hex's C asks of its app. This program looks by itself, so nothing has to wake it.
#include "hex_host.h"
#include <time.h>

uint64_t hex_mac_now_ns(void) {
    struct timespec t = {0, 0};
    (void)clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000u + (uint64_t)t.tv_nsec;
}

void hex_mac_wake_ui(void) {}
