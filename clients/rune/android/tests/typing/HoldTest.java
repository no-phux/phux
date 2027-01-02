package dev.phux.phone;

import android.view.GestureDetector;

import org.bloodlang.ui.BloodView;

import java.lang.reflect.Field;

/** The renderer hears of a finger that rests, and the view still gets every touch. */
public final class HoldTest {
    public static void main(String[] args) throws Exception {
        Field raw = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        raw.setAccessible(true);
        BloodView seen = (BloodView) ((sun.misc.Unsafe) raw.get(null)).allocateInstance(BloodView.class);
        Hold.listen(null, seen, 10);
        assert !GestureDetector.waitsForSecondTap : "a finger after a tap may wander";
        assert !seen.touched.onTouch(seen, null) : "the touch was kept from Blood";
        assert seen.holds == 1 : "it heard of " + seen.holds;
        System.out.println("A finger that rests is told to the renderer");
    }
}
