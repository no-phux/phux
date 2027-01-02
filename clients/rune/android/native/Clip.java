package dev.phux.phone;

import android.content.ClipData;
import android.content.ClipboardManager;

/** Text from a clipboard: the system's, or that of a keyboard app, which comes in one piece like a word. */
final class Clip {
    private Clip() {}

    static String text(ClipboardManager clip) {
        ClipData data = clip.getPrimaryClip();
        CharSequence value = data == null ? null : data.getItemAt(0).getText();
        return value == null ? "" : value.toString();
    }

    /** Whether a line break is inside, and not only the Enter at its end. Nobody types that in one piece. */
    static boolean hasLines(CharSequence text) {
        String before = text.toString().replaceFirst("(\r\n|\r|\n)\\z", "");
        return !before.trim().isEmpty() && (before.indexOf('\n') >= 0 || before.indexOf('\r') >= 0);
    }
}
