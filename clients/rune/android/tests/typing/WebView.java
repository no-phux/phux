package android.webkit;

import android.view.KeyEvent;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

/** Counts the keys that the page gets. */
public class WebView extends android.view.View {
    public int keys;
    public InputConnection field;

    public WebView(android.content.Context context) { super(context); }

    @Override public boolean dispatchKeyEvent(KeyEvent event) { keys++; return true; }
    @Override public boolean onKeyPreIme(int code, KeyEvent event) { return false; }
    @Override public InputConnection onCreateInputConnection(EditorInfo info) {
        return field;
    }
}
