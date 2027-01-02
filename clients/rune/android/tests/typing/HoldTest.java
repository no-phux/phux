package dev.phux.phone;

import android.view.GestureDetector;
import android.view.MotionEvent;

import org.bloodlang.ui.BloodView;

import java.lang.reflect.Field;

/** The renderer hears of a finger that rests, and the view still gets every touch. The editor hears that one lands:
 *  what is composed then goes before a key of the row. */
public final class HoldTest {
    public static void main(String[] args) throws Exception {
        Field raw = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        raw.setAccessible(true);
        BloodView seen = (BloodView) ((sun.misc.Unsafe) raw.get(null)).allocateInstance(BloodView.class);
        int[] landed = {0};
        Hold.listen(null, seen, 10, () -> landed[0]++);
        assert !GestureDetector.waitsForSecondTap : "a finger after a tap may wander";
        MotionEvent touch = new MotionEvent();
        assert !seen.touched.onTouch(seen, touch) : "the touch was kept from Blood";
        assert seen.holds == 1 : "it heard of " + seen.holds;
        assert landed[0] == 1 : "the editor did not hear that a finger landed";
        touch.action = MotionEvent.ACTION_MOVE;
        seen.touched.onTouch(seen, touch);
        assert landed[0] == 1 : "a finger that moves landed again";
        System.out.println("A finger that rests is told to the renderer");
    }
}
