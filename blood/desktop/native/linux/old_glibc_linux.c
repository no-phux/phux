/* A build on glibc 2.38 or newer gives strtol and sscanf names that an older glibc does not have. With them here,
 * the app also runs on Debian 12 and Ubuntu 22.04. What differs is that the newer ones read 0b as binary. No header
 * of those two is included, as it would rename the plain ones too. */
#include <stdarg.h>

extern long plain_strtol(const char *text, char **end, int base) __asm__("strtol");
extern int plain_vsscanf(const char *text, const char *format, va_list args) __asm__("vsscanf");

long __isoc23_strtol(const char *text, char **end, int base);
long __isoc23_strtol(const char *text, char **end, int base) { return plain_strtol(text, end, base); }

int __isoc23_sscanf(const char *text, const char *format, ...);
int __isoc23_sscanf(const char *text, const char *format, ...) {
    va_list args;
    va_start(args, format);
    int found = plain_vsscanf(text, format, args);
    va_end(args);
    return found;
}
