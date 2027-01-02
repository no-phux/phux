package dev.phux.phone;

import org.bloodlang.ui.BloodView;

import java.lang.reflect.Field;
import java.util.HashMap;
import java.util.concurrent.Executors;

/** The app's other screens are always dark: a light workspace must not leave them its dark status icons. */
public final class IconsTest {
    private static sun.misc.Unsafe unsafe;

    public static void main(String[] args) throws Exception {
        Field raw = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        raw.setAccessible(true);
        unsafe = (sun.misc.Unsafe) raw.get(null);
        BloodView seen = (BloodView) unsafe.allocateInstance(BloodView.class);
        seen.darkIcons = true;
        Workspace workspace = (Workspace) unsafe.allocateInstance(Workspace.class);
        set(workspace, "surface", seen);
        set(workspace, "pending", new HashMap<>());
        set(workspace, "worker", Executors.newSingleThreadExecutor());
        set(workspace, "copier", Executors.newSingleThreadExecutor());
        try { workspace.close(); }
        // It ends where it hides the keyboard, which android.jar cannot.
        catch (RuntimeException stub) { assert "Stub!".equals(stub.getMessage()) : stub; }
        assert !seen.darkIcons : "dark status icons outlive the workspace";
        System.out.println("A workspace that closes takes its dark status icons along");
    }

    private static void set(Object of, String name, Object value) throws Exception {
        unsafe.putObject(of, unsafe.objectFieldOffset(Workspace.class.getDeclaredField(name)), value);
    }
}
