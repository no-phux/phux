package android.view;

/** The platform's, whose methods throw outside of Android. It has what the page asks a key. */
public class KeyEvent {
    public static final int ACTION_DOWN = 0, ACTION_UP = 1;
    public static final int KEYCODE_BACK = 4, KEYCODE_A = 29, KEYCODE_C = 31, KEYCODE_Z = 54, KEYCODE_SPACE = 62, KEYCODE_ESCAPE = 111;
    public boolean ctrl, alt, shift;
    public int action;

    public boolean isCtrlPressed() { return ctrl; }
    public boolean isAltPressed() { return alt; }
    public boolean isShiftPressed() { return shift; }
    public int getAction() { return action; }
}
