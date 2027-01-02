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

    /** Whether a key is the app's before Gboard sees it. That keeps an Escape now and then, which is its own only while
     *  it composes. And for a letter it writes the one of its layout, whatever Control or Alt say. It still sees that
     *  letter come up: for an Alt with no key between it opens its emoji. At Control-Shift-Space it changes its
     *  language: with `copies` that key is a command's, Copy Mode unless somebody gave it another. */
    static boolean first(int code, KeyEvent event, boolean idle, boolean copies) {
        if (code == KeyEvent.KEYCODE_SPACE)
            return copies && event.isCtrlPressed() && event.isShiftPressed() && !event.isAltPressed() && event.getAction() == KeyEvent.ACTION_DOWN;
        if (code < KeyEvent.KEYCODE_A || code > KeyEvent.KEYCODE_Z) return code == KeyEvent.KEYCODE_ESCAPE && idle;
        return (event.isCtrlPressed() || event.isAltPressed()) && event.getAction() == KeyEvent.ACTION_DOWN;
    }

    /** A key with its UI_MOD_* above it. Android presses a held key again, and Blood does a command only for the first. */
    static int packed(int key, boolean cmd, boolean ctrl, boolean alt, boolean shift, boolean again) {
        return ((cmd ? 1 : 0) | (shift ? 2 : 0) | (alt ? 4 : 0) | (ctrl ? 8 : 0) | (again ? 16 : 0)) << 16 | key;
    }

    /** The codes of Blood's ui_host_abi.h, or 0 for a key that writes text. */
    static int namedKey(int code) {
        if (code >= KeyEvent.KEYCODE_F1 && code <= KeyEvent.KEYCODE_F12) return 0xf704 + code - KeyEvent.KEYCODE_F1;
        switch (code) {
            case KeyEvent.KEYCODE_DEL: return 127;
            case KeyEvent.KEYCODE_ENTER: return 13;
            case KeyEvent.KEYCODE_TAB: return 9;
            case KeyEvent.KEYCODE_ESCAPE: return 27;
            case KeyEvent.KEYCODE_DPAD_UP: return 0xf700;
            case KeyEvent.KEYCODE_DPAD_DOWN: return 0xf701;
            case KeyEvent.KEYCODE_DPAD_LEFT: return 0xf702;
            case KeyEvent.KEYCODE_DPAD_RIGHT: return 0xf703;
            case KeyEvent.KEYCODE_INSERT: return 0xf727;
            case KeyEvent.KEYCODE_FORWARD_DEL: return 0xf728;
            case KeyEvent.KEYCODE_MOVE_HOME: return 0xf729;
            case KeyEvent.KEYCODE_MOVE_END: return 0xf72b;
            case KeyEvent.KEYCODE_PAGE_UP: return 0xf72c;
            case KeyEvent.KEYCODE_PAGE_DOWN: return 0xf72d;
            default: return 0;
        }
    }
}
