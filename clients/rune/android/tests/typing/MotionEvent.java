package android.view;

/** The platform's, whose methods throw outside of Android. It has what a touch is asked. */
public class MotionEvent {
    public static final int ACTION_DOWN = 0, ACTION_MOVE = 2;
    public int action;

    public int getActionMasked() { return action; }
}
