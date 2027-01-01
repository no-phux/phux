/* Why no window opens. Asked only once that has happened. See ../app_native.h. */
#include "../app_native.h"

#include <dlfcn.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

static bool is_set(const char *name) {
    const char *value = getenv(name);
    return value != NULL && value[0] != '\0';
}

static bool has_fonts(void) {
    void *lib = dlopen("libfontconfig.so.1", RTLD_NOW | RTLD_LOCAL);
    if (lib == NULL) return false;
    /* FcFontSet begins with the number of its fonts. FcSetSystem is 0. */
    int *(*fonts)(void *, int) = (int *(*)(void *, int))dlsym(lib, "FcConfigGetFonts");
    const int *all = fonts != NULL ? fonts(NULL, 0) : NULL;
    return all != NULL && *all > 0;
}

/* Vulkan's headers are not needed to build the app, so this is written out. */
typedef struct {
    int32_t type;
    const void *next;
    uint32_t flags;
    const void *app;
    uint32_t layers;
    const void *layer_names;
    uint32_t extensions;
    const void *extension_names;
} InstanceInfo;
typedef int32_t (*CreateInstance)(const InstanceInfo *, const void *, void **);
typedef int32_t (*ListDevices)(void *, uint32_t *, void **);

static bool has_driver(void) {
    void *lib = dlopen("libvulkan.so.1", RTLD_NOW | RTLD_LOCAL);
    if (lib == NULL) return false;
    CreateInstance create = (CreateInstance)dlsym(lib, "vkCreateInstance");
    ListDevices list = (ListDevices)dlsym(lib, "vkEnumeratePhysicalDevices");
    void *instance = NULL;
    uint32_t count = 0;
    if (create == NULL || list == NULL || create(&(InstanceInfo){ .type = 1 }, NULL, &instance) != 0) return false;
    /* The app ends now, so the instance is left to the system. */
    return list(instance, &count, NULL) == 0 && count > 0;
}

int32_t phux_native_lacks(void) {
    if (!is_set("WAYLAND_DISPLAY") && !is_set("DISPLAY")) return NATIVE_LACKS_DISPLAY;
    if (!has_fonts()) return NATIVE_LACKS_FONTS;
    return has_driver() ? NATIVE_LACKS_NOTHING : NATIVE_LACKS_DRIVER;
}
