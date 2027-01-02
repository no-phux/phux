package dev.phux.phone;

import org.bloodlang.ui.BloodView;

import java.lang.reflect.Field;

/** Android's Back goes to the workspace, which knows what is open. It leaves at once only when nobody there takes it. */
public final class BackTest {
    private static sun.misc.Unsafe unsafe;

    public static void main(String[] args) throws Exception {
        Field raw = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        raw.setAccessible(true);
        unsafe = (sun.misc.Unsafe) raw.get(null);
        BloodView seen = (BloodView) unsafe.allocateInstance(BloodView.class);
        Workspace workspace = (Workspace) unsafe.allocateInstance(Workspace.class);
        set(workspace, "surface", seen);
        Back back = new Back();
        set(workspace, "back", back);
        PhoneActivity activity = (PhoneActivity) unsafe.allocateInstance(PhoneActivity.class);
        set(activity, "workspace", workspace);

        activity.onBackPressed();
        activity.onBackPressed();
        assert seen.backs == 2 : "the workspace heard of " + seen.backs + " of 2";

        // The renderer took the first one long ago, or never.
        var backed = Workspace.class.getDeclaredMethod("backed");
        backed.setAccessible(true);
        backed.invoke(workspace);
        assert workspace.back();
        set(back, "since", System.nanoTime() - 2_000_000_000L);
        assert !workspace.back() : "a renderer that is stuck keeps the person in";
        backed.invoke(workspace);
        seen.gone = true;
        assert !workspace.back();
        System.out.println("Back asks the workspace, and leaves one that does not answer");
    }

    private static void set(Object of, String name, Object value) throws Exception {
        Field field = of.getClass().getDeclaredField(name);
        long at = unsafe.objectFieldOffset(field);
        if (value instanceof Long) unsafe.putLongVolatile(of, at, (Long) value);
        else unsafe.putObject(of, at, value);
    }
}
