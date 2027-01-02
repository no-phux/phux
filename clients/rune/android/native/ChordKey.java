package dev.phux.phone;

import android.view.KeyEvent;

/** The character of a key for a chord with Ctrl or Meta. A layout without Latin letters, such as the Korean or the
 *  Russian one, writes another letter on the key C, and Ctrl+C there is still Ctrl+C. A layout that moves the Latin
 *  letters moves Android's codes with them. */
final class ChordKey {
    private ChordKey() {}

    static int of(int code, int written) {
        boolean letter = code >= KeyEvent.KEYCODE_A && code <= KeyEvent.KEYCODE_Z;
        // Hebrew writes "/" on Q, Greek ";".
        if (written > 0 && written < 128 && (!letter || Character.isLetter(written))) return written;
        if (letter) return 'a' + code - KeyEvent.KEYCODE_A;
        if (code >= KeyEvent.KEYCODE_0 && code <= KeyEvent.KEYCODE_9) return '0' + code - KeyEvent.KEYCODE_0;
        switch (code) {
            case KeyEvent.KEYCODE_COMMA: return ',';
            case KeyEvent.KEYCODE_PERIOD: return '.';
            case KeyEvent.KEYCODE_GRAVE: return '`';
            case KeyEvent.KEYCODE_MINUS: return '-';
            case KeyEvent.KEYCODE_EQUALS: return '=';
            case KeyEvent.KEYCODE_LEFT_BRACKET: return '[';
            case KeyEvent.KEYCODE_RIGHT_BRACKET: return ']';
            case KeyEvent.KEYCODE_BACKSLASH: return '\\';
            case KeyEvent.KEYCODE_SEMICOLON: return ';';
            case KeyEvent.KEYCODE_APOSTROPHE: return '\'';
            case KeyEvent.KEYCODE_SLASH: return '/';
            default: return written;
        }
    }

    /** A key with its UI_MOD_* above it. Android presses a held key again, and Blood does a command only for the first. */
    static int packed(int key, boolean cmd, boolean ctrl, boolean alt, boolean shift, boolean again) {
        return ((cmd ? 1 : 0) | (shift ? 2 : 0) | (alt ? 4 : 0) | (ctrl ? 8 : 0) | (again ? 16 : 0)) << 16 | key;
    }
}
