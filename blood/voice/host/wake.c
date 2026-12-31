// What Hex's C asks of its app. This program looks by itself, so nothing has to wake it.
#include "hex_host.h"
#include <time.h>

uint64_t hex_mac_now_ns(void) {
    struct timespec t = {0, 0};
    (void)clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000u + (uint64_t)t.tv_nsec;
}

void hex_mac_wake_ui(void) {}

#ifdef __linux__
#include <stdlib.h>
#include <sys/random.h>
// The C++ library takes its random numbers from this, which Ubuntu 22.04 does not have either.
uint32_t arc4random(void) {
    uint32_t n = 0;
    if (getrandom(&n, sizeof n, 0) != (ssize_t)sizeof n) abort();
    return n;
}

// The headers of a newer glibc send these to names that Ubuntu 22.04 does not have. All that the newer ones add is
// numbers in base 2, which the engine never reads.
extern long phux_strtol(const char *, char **, int) __asm__("strtol");
extern long long phux_strtoll(const char *, char **, int) __asm__("strtoll");
extern unsigned long phux_strtoul(const char *, char **, int) __asm__("strtoul");
extern unsigned long long phux_strtoull(const char *, char **, int) __asm__("strtoull");
long __isoc23_strtol(const char *s, char **end, int base) { return phux_strtol(s, end, base); }
long long __isoc23_strtoll(const char *s, char **end, int base) { return phux_strtoll(s, end, base); }
unsigned long __isoc23_strtoul(const char *s, char **end, int base) { return phux_strtoul(s, end, base); }
unsigned long long __isoc23_strtoull(const char *s, char **end, int base) { return phux_strtoull(s, end, base); }
#endif
