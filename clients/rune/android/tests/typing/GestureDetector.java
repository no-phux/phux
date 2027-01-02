package android.view;

/** Says at once that a finger rests, which the phone's does after its own time. */
public class GestureDetector {
    public interface OnDoubleTapListener {}
    public interface OnGestureListener { void onLongPress(MotionEvent down); }

    public static class SimpleOnGestureListener implements OnGestureListener, OnDoubleTapListener {
        public void onLongPress(MotionEvent down) {}
    }

    public static boolean waitsForSecondTap;
    private final OnGestureListener told;

    public GestureDetector(android.content.Context context, OnGestureListener told) {
        this.told = told;
        waitsForSecondTap = true;
    }

    public void setOnDoubleTapListener(OnDoubleTapListener none) { waitsForSecondTap = none != null; }

    public boolean onTouchEvent(MotionEvent event) {
        told.onLongPress(event);
        return true;
    }
}
