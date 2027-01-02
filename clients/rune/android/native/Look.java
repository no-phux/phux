package dev.phux.phone;

import android.content.res.Configuration;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** How the phone looks: dark or light, and how large its text is. What the app itself was set to is Blood's to keep. */
final class Look {
    private Look() {}

    /** As `look` in view.c reads it. */
    static byte[] of(Configuration phone) {
        boolean dark = (phone.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
        return ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putInt(dark ? 1 : 0).putFloat(phone.fontScale).array();
    }
}
