package dev.phux.phone;

import android.content.res.Configuration;

import org.bloodlang.ui.BloodView;

import java.lang.reflect.Field;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.List;

/** An open workspace hears at once that the phone turned dark or its text grew, and nothing of other changes. */
public final class LookTest {
    private static sun.misc.Unsafe unsafe;

    public static void main(String[] args) throws Exception {
        Field raw = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        raw.setAccessible(true);
        unsafe = (sun.misc.Unsafe) raw.get(null);
        BloodView seen = (BloodView) unsafe.allocateInstance(BloodView.class);
        seen.looks = new ArrayList<>();
        Workspace workspace = (Workspace) unsafe.allocateInstance(Workspace.class);
        set(workspace, "surface", seen);
        set(workspace, "look", Look.of(phone(Configuration.UI_MODE_NIGHT_NO, 1f)));
        PhoneActivity activity = (PhoneActivity) unsafe.allocateInstance(PhoneActivity.class);

        // The list of computers, where no workspace is open.
        change(activity, phone(Configuration.UI_MODE_NIGHT_YES, 1f));
        set(activity, "workspace", workspace);
        Configuration turned = phone(Configuration.UI_MODE_NIGHT_NO, 1f);
        turned.orientation = Configuration.ORIENTATION_LANDSCAPE;
        change(activity, turned);
        assert seen.looks.isEmpty() : "a turned phone looks the same";

        change(activity, phone(Configuration.UI_MODE_NIGHT_YES, 1f));
        change(activity, phone(Configuration.UI_MODE_NIGHT_YES, 1.8f));
        change(activity, phone(Configuration.UI_MODE_NIGHT_YES, 1.8f));
        change(activity, phone(Configuration.UI_MODE_NIGHT_NO, 1.8f));
        assert seen.looks.equals(List.of("dark 1.0", "dark 1.8", "light 1.8")) : "it heard " + seen.looks;

        // A renderer that only opens now reads the last one.
        Field kept = Workspace.class.getDeclaredField("look");
        kept.setAccessible(true);
        ByteBuffer last = ByteBuffer.wrap((byte[]) kept.get(workspace)).order(ByteOrder.LITTLE_ENDIAN);
        assert last.getInt() == 0 && last.getFloat() == 1.8f;
        System.out.println("An open workspace follows the phone's theme and text size");
    }

    private static Configuration phone(int night, float text) throws Exception {
        Configuration phone = (Configuration) unsafe.allocateInstance(Configuration.class);
        phone.uiMode = Configuration.UI_MODE_TYPE_NORMAL | night;
        phone.fontScale = text;
        return phone;
    }

    private static void change(PhoneActivity activity, Configuration phone) {
        try { activity.onConfigurationChanged(phone); }
        // It ends in the Activity of android.jar, which does nothing.
        catch (RuntimeException stub) { assert "Stub!".equals(stub.getMessage()) : stub; }
    }

    private static void set(Object of, String name, Object value) throws Exception {
        unsafe.putObject(of, unsafe.objectFieldOffset(of.getClass().getDeclaredField(name)), value);
    }
}
