package android.view.inputmethod;

/** The platform's, whose methods throw outside of Android. It has those that the page's editor overrides. */
public abstract class InputConnectionWrapper implements InputConnection {
    public InputConnectionWrapper(InputConnection target, boolean mutable) { }

    @Override public boolean setComposingText(CharSequence text, int cursor) { return true; }
    @Override public boolean setComposingText(CharSequence text, int cursor, TextAttribute about) { return true; }
    @Override public boolean setComposingRegion(int start, int end) { return true; }
    @Override public boolean setComposingRegion(int start, int end, TextAttribute about) { return true; }
    @Override public boolean commitText(CharSequence text, int cursor) { return true; }
    @Override public boolean commitText(CharSequence text, int cursor, TextAttribute about) { return true; }
    @Override public boolean finishComposingText() { return true; }
}
