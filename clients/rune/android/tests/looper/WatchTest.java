package dev.phux.phone;

import android.os.Looper;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.HashMap;

/** News on a connection wakes the workspace each time, also when its next turn comes before the Looper's. */
public final class WatchTest {
    public static void main(String[] args) throws Exception {
        Field raw = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        raw.setAccessible(true);
        sun.misc.Unsafe unsafe = (sun.misc.Unsafe) raw.get(null);
        Class<?> type = Class.forName("dev.phux.phone.Workspace");
        Object workspace = unsafe.allocateInstance(type);
        set(workspace, "watching", new HashMap<>());
        for (String name : new String[]{"view", "surface"})
            set(workspace, name, unsafe.allocateInstance(type.getDeclaredField(name).getType()));
        Method watch = type.getDeclaredMethod("watch", int[].class);
        watch.setAccessible(true);
        for (int turn = 1; turn <= 3; turn++) {
            watch.invoke(workspace, (Object) new int[]{7});
            assert Looper.myQueue().readable() == 1 : "nothing wakes the workspace for news " + turn;
        }
        watch.invoke(workspace, (Object) new int[]{7});
        watch.invoke(workspace, (Object) new int[0]);
        assert Looper.myQueue().readable() == 0 : "a connection that rests wakes the workspace";
        System.out.println("The workspace hears each news of a connection");
    }

    private static void set(Object of, String name, Object value) throws Exception {
        Field field = of.getClass().getDeclaredField(name);
        field.setAccessible(true);
        field.set(of, value);
    }
}
