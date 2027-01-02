package dev.phux.phone;

import android.content.Context;
import android.view.GestureDetector;
import android.view.MotionEvent;

import org.bloodlang.ui.BloodView;

/** A finger that rests, by Android's own time and slop. view.c decides what it rests on. */
final class Hold extends GestureDetector.SimpleOnGestureListener {
    private final BloodView surface;
    private final int code;

    private Hold(BloodView surface, int code) { this.surface = surface; this.code = code; }

    static void listen(Context context, BloodView surface, int code) {
        GestureDetector finger = new GestureDetector(context, new Hold(surface, code));
        // After a tap it would let the next finger wander and still rest.
        finger.setOnDoubleTapListener(null);
        surface.setOnTouchListener((view, event) -> {
            finger.onTouchEvent(event);
            return false;
        });
    }

    @Override public void onLongPress(MotionEvent down) { surface.postEvent(code, null); }
}
