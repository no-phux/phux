/* The menu bar of a macOS app and what the system asks of it, for `../app.blood`. All but
 * phux_native_app_event_* belong to the main thread. */
#ifndef PHUX_NATIVE_APP_MAC_H
#define PHUX_NATIVE_APP_MAC_H

#include <stdint.h>

/* Results; `status_to_error` reads them. */
#define NATIVE_OK              0
#define NATIVE_ERR_INVALID_ARG (-3)
#define NATIVE_ERR_FAILED      (-4)
#define NATIVE_ERR_NO_APP      (-5)

#define NATIVE_MAX_INPUT_BYTES ((uint64_t)1048576u)

/* Events kept while the app does not take them; the oldest go first. */
#define NATIVE_APP_EVENT_CAP 256

int32_t phux_native_app_start(void);

/* `encoded` is what `encode_menus` writes. Changes nothing when it is malformed. */
int32_t phux_native_app_set_menus(const uint8_t *encoded, uint64_t len);

/* The oldest event: a kind byte ('m' menu, 'o' open, 's' service), then texts that each end in NUL.
 * `len` is 0 when there is none; `take` removes it when `cap` holds it and returns its length. */
uint64_t phux_native_app_event_len(void);
uint64_t phux_native_app_event_take(uint8_t *out, uint64_t cap);

#endif
