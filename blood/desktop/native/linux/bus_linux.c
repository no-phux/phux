/* Loads libdbus when it is first wanted: an app that links it does not start where it is missing. */
#define NATIVE_BUS_BY_LINK
#include "bus_linux.h"

#ifdef NATIVE_HAS_BUS
#include <dlfcn.h>

#ifndef NATIVE_BUS_LIBRARY
#define NATIVE_BUS_LIBRARY "libdbus-1.so.3"
#endif

NativeBusCalls native_bus_calls;

bool native_bus_load(void) {
    static bool tried = false, loaded = false;
    if (tried) return loaded;
    tried = true;
    void *lib = dlopen(NATIVE_BUS_LIBRARY, RTLD_NOW | RTLD_LOCAL);
    if (lib == NULL) return false;
#define LOAD(name) if ((native_bus_calls.name = (typeof(name) *)dlsym(lib, #name)) == NULL) return false;
    NATIVE_BUS_CALLS(LOAD)
#undef LOAD
    return loaded = true;
}
#endif
