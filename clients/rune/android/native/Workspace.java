package dev.phux.phone;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Looper;
import android.os.MessageQueue;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import android.system.ErrnoException;
import android.system.Os;
import android.text.InputType;
import android.view.HapticFeedbackConstants;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.webkit.MimeTypeMap;
import android.widget.FrameLayout;
import android.widget.Toast;

import org.bloodlang.ui.BloodView;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.UUID;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import static java.nio.charset.StandardCharsets.UTF_8;

/** Context of one BloodView. Only its render thread enters the shared phone ABI. */
final class Workspace extends ContextWrapper {
    // The external event codes in view.c.
    private static final int SAVE = 1, ANSWER = 2, CONNECTED = 3, COMMIT = 4, PREEDIT = 5, KEY = 6, BACK = 7, PASTE = 8, LOOK = 9, HOLD = 10;
    final FrameLayout view;
    private final BloodView surface;
    private final View editor;
    private final String name, endpoint, path;
    private final byte[] identity;
    private final Runnable home;
    private final Activity activity;
    /** The order that the open picker answers, or 0. */
    private int attaching;
    /** What the renderer opens with. */
    private volatile byte[] look;
    private volatile boolean closed;
    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    /** A file from the cloud can take minutes, and must not keep a connection waiting. */
    private final ExecutorService copier = Executors.newSingleThreadExecutor();
    private final HashMap<Integer, ParcelFileDescriptor> pending = new HashMap<>();

    static boolean available(Context context) {
        if (Build.VERSION.SDK_INT < 28 || !Build.SUPPORTED_ABIS[0].equals("arm64-v8a")) return false;
        if (!context.getPackageManager().hasSystemFeature(PackageManager.FEATURE_VULKAN_HARDWARE_VERSION, 0x401000))
            return false;
        try {
            // All computers share settings. Give Blood a private home before the first render thread starts.
            Os.setenv("XDG_CONFIG_HOME", context.getFilesDir().getAbsolutePath(), true);
            System.loadLibrary("phux_workspace");
            return true;
        } catch (ErrnoException | LinkageError unavailable) { return false; }
    }

    static boolean supports(JSONObject entry) {
        JSONObject config = entry.optJSONObject("configuration");
        return config != null && config.optString("key_id").matches("[0-9a-f]{32}");
    }

    Workspace(Activity context, JSONObject entry, Runnable home) {
        super(context);
        activity = context;
        this.home = home;
        identity = entry.toString().getBytes(UTF_8);
        JSONObject config = entry.optJSONObject("configuration");
        endpoint = config.optString("endpoint");
        name = config.optString("name", "").isEmpty() ? endpoint : config.optString("name");
        String key = config.optString("key_id");
        path = new File(getNoBackupFilesDir(), "workspace/" + key).getPath();
        look = Look.of(getResources().getConfiguration());
        view = new FrameLayout(this);
        surface = new BloodView(this);
        Hold.listen(this, surface, HOLD);
        view.addView(surface);
        editor = new Editor();
        view.addView(editor, 1, 1);
        editor.requestFocus();
    }

    private static byte[] number(int n) {
        return ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(n).array();
    }

    private final Back back = new Back();
    /** Goes one level back, or gives the order to leave. False when it has to be left from here. */
    boolean back() { return back.waits() && surface.postEvent(BACK, null); }
    private void backed() { back.taken(); }

    /** Android tells of a turn or a keyboard here too. */
    void look(Configuration phone) {
        byte[] now = Look.of(phone);
        if (Arrays.equals(now, look)) return;
        look = now;
        surface.postEvent(LOOK, now);
    }

    void save() { surface.postEvent(SAVE, null); }

    private boolean answer(int n, String value) {
        byte[] text = value.getBytes(UTF_8);
        return surface.postEvent(ANSWER, ByteBuffer.allocate(4 + text.length).put(number(n)).put(text).array());
    }

    // A queued event may be discarded on detach. Transfer ownership only when
    // the renderer actually takes the descriptor.
    private synchronized int take(int line) {
        ParcelFileDescriptor socket = pending.remove(line);
        return socket == null ? -1 : socket.detachFd();
    }

    private static void discard(ParcelFileDescriptor socket) {
        if (socket == null) return;
        try { socket.close(); } catch (IOException ignored) { }
    }

    private synchronized void connected(int line, int fd) {
        ParcelFileDescriptor socket = fd < 0 ? null : ParcelFileDescriptor.adoptFd(fd);
        if (closed || !surface.postEvent(CONNECTED, number(line))) { discard(socket); return; }
        discard(pending.put(line, socket));
    }

    synchronized void close() {
        closed = true;
        // Other screens are dark.
        surface.setDarkStatusBarIcons(false);
        worker.shutdownNow();
        copier.shutdownNow();
        for (ParcelFileDescriptor socket : pending.values()) discard(socket);
        pending.clear();
        hide();
    }

    private final HashMap<Integer, ParcelFileDescriptor> watching = new HashMap<>();

    // Called on BloodView's Looper. A one-shot listener avoids blocking input
    // or repeatedly waking the renderer before it has consumed the data.
    private void watch(int[] fds) {
        watching.entrySet().removeIf(entry -> {
            if (fds != null) for (int fd : fds) if (entry.getKey() == fd) return false;
            unwatch(entry.getValue());
            return true;
        });
        if (fds == null || closed) return;
        for (int fd : fds) if (!watching.containsKey(fd)) listen(fd);
    }

    // Closed while the Looper still has it, a duplicate stays in its epoll set.
    // The next one gets the same number, is refused there, and wakes nobody.
    private static void unwatch(ParcelFileDescriptor socket) {
        Looper.myQueue().removeOnFileDescriptorEventListener(socket.getFileDescriptor());
        discard(socket);
    }

    private void listen(int fd) {
        try {
            ParcelFileDescriptor socket = ParcelFileDescriptor.fromFd(fd);
            watching.put(fd, socket);
            Looper.myQueue().addOnFileDescriptorEventListener(socket.getFileDescriptor(),
                    MessageQueue.OnFileDescriptorEventListener.EVENT_INPUT, (file, events) -> {
                        unwatch(watching.remove(fd));
                        view.post(surface::requestFrame);
                        return 0;
                    });
        } catch (IOException failed) { view.postDelayed(surface::requestFrame, 100); }
    }

    private void order(byte[] bytes) {
        view.post(() -> {
            if (closed) return;
            try { dispatch(new JSONObject(new String(bytes, UTF_8))); }
            catch (JSONException malformed) { home.run(); }
        });
    }

    private void dispatch(JSONObject order) throws JSONException {
        String what = order.getString("what");
        String text = order.optString("text");
        int n = order.optInt("n");
        switch (what) {
            case "hosts":
                JSONObject host = new JSONObject().put("name", name).put("endpoint", endpoint).put("enabled", true);
                answer(n, new JSONObject().put("hosts", new JSONArray().put(host)).toString());
                break;
            case "dial":
                worker.execute(() -> connected(n, name.equals(text) ? PhoneActivity.dial(identity, true) : -1));
                break;
            case "computers": home.run(); break;
            case "old":
                Toast.makeText(this, "This workspace needs a phux 2 server", Toast.LENGTH_LONG).show();
                home.run();
                break;
            case "keyboard": toggle(); break;
            case "ground": surface.setDarkStatusBarIcons(text.equals("light")); break;
            default: system(what, n, text);
        }
    }

    private void system(String what, int n, String text) {
        ClipboardManager clip = getSystemService(ClipboardManager.class);
        switch (what) {
            case "copy": clip.setPrimaryClip(ClipData.newPlainText("phux", text)); break;
            case "paste": answer(n, Clip.text(clip)); break;
            case "ring": case "tap": view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP); break;
            case "hold": view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS); break;
            case "link": openLink(Uri.parse(text)); break;
            case "attach": attach(n); break;
        }
    }

    static final int ATTACH = 7;
    /** Under the 64 MiB that a server takes, and as many at once as on an iPhone. */
    private static final int MOST_BYTES = 48 * 1024 * 1024, MOST_FILES = 10;

    /** The system's picker has the photos and the files. It gives only what was picked, so this asks for no permission. */
    private void attach(int n) {
        attaching = n;
        Intent pick = new Intent(Intent.ACTION_GET_CONTENT).setType("*/*").addCategory(Intent.CATEGORY_OPENABLE)
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
        try { activity.startActivityForResult(pick, ATTACH); }
        catch (android.content.ActivityNotFoundException unavailable) {
            attached(n, new ArrayList<>(), "This phone has no app to pick a file with.");
        }
    }

    void picked(Intent data) {
        int n = attaching;
        attaching = 0;
        if (n == 0 || closed) return;
        List<Uri> all = new ArrayList<>();
        ClipData several = data == null ? null : data.getClipData();
        if (several != null) for (int i = 0; i < several.getItemCount() && i < MOST_FILES; i++) all.add(several.getItemAt(i).getUri());
        else if (data != null && data.getData() != null) all.add(data.getData());
        copier.execute(() -> {
            List<String> paths = new ArrayList<>();
            for (Uri uri : all) {
                String path = copied(uri);
                if (path != null) { paths.add(path); continue; }
                // A part of it would look like all.
                remove(paths);
                attached(n, new ArrayList<>(), "A file could not be read, or is larger than 48 MB, so nothing was attached.");
                return;
            }
            // Blood takes them away once it has them.
            if (closed || !attached(n, paths, "")) remove(paths);
        });
    }

    private static void remove(List<String> paths) { for (String path : paths) new File(path).delete(); }

    private boolean attached(int n, List<String> paths, String fault) {
        try { return answer(n, new JSONObject().put("files", new JSONArray(paths)).put("fault", fault).toString()); }
        catch (JSONException impossible) { throw new IllegalStateException(impossible); }
    }

    /** A copy that Blood sends and then takes away, or null. */
    private String copied(Uri uri) {
        String type = getContentResolver().getType(uri);
        String kind = type != null && type.startsWith("image/") ? "photo" : "file";
        File file = new File(getCacheDir(), kind + "-" + UUID.randomUUID().toString().substring(0, 8) + "." + extension(uri, type));
        try (InputStream in = getContentResolver().openInputStream(uri); OutputStream out = new FileOutputStream(file)) {
            byte[] part = new byte[65536];
            int total = 0;
            for (int n; in != null && (n = in.read(part)) > 0; out.write(part, 0, n)) if ((total += n) > MOST_BYTES) break;
            if (total > 0 && total <= MOST_BYTES) return file.getPath();
        } catch (IOException | RuntimeException unreadable) { /* The provider is another app: whatever it throws, there is no file. */ }
        file.delete();
        return null;
    }

    /** What a server takes as an extension: 1 to 16 small letters and digits. */
    private String extension(Uri uri, String type) {
        String name = "";
        try (Cursor row = getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (row != null && row.moveToFirst() && row.getString(0) != null) name = row.getString(0);
        } catch (RuntimeException unnamed) { /* Its type says enough. */ }
        String given = name.substring(name.lastIndexOf('.') + 1).toLowerCase(Locale.ROOT);
        if (name.indexOf('.') >= 0 && given.matches("[a-z0-9]{1,16}")) return given;
        String known = MimeTypeMap.getSingleton().getExtensionFromMimeType(type);
        return known != null && known.matches("[a-z0-9]{1,16}") ? known : "bin";
    }

    private void openLink(Uri uri) {
        if (!"https".equals(uri.getScheme()) && !"http".equals(uri.getScheme())) return;
        try { startActivity(new Intent(Intent.ACTION_VIEW, uri)); }
        catch (android.content.ActivityNotFoundException unavailable) {
            Toast.makeText(this, "No browser available", Toast.LENGTH_SHORT).show();
        }
    }

    private void hide() {
        getSystemService(InputMethodManager.class).hideSoftInputFromWindow(view.getWindowToken(), 0);
    }

    private void toggle() {
        if (keyboardVisible()) hide();
        else input(1);
    }

    private boolean keyboardVisible() {
        android.view.WindowInsets insets = view.getRootWindowInsets();
        if (Build.VERSION.SDK_INT >= 30)
            return insets != null && insets.isVisible(android.view.WindowInsets.Type.ime());
        android.graphics.Rect visible = new android.graphics.Rect();
        view.getWindowVisibleDisplayFrame(visible);
        return view.getRootView().getHeight() - visible.bottom > 100 * getResources().getDisplayMetrics().density;
    }

    private void input(int to) {
        view.post(() -> {
            if (closed) return;
            if (to == 0) { hide(); return; }
            editor.requestFocus();
            getSystemService(InputMethodManager.class).showSoftInput(editor, 0);
        });
    }

    private void key(int key) { surface.postEvent(KEY, number(key)); }

    private final class Editor extends View {
        /** What the keyboard app has not settled yet. */
        private String composing = "";
        Editor() {
            super(Workspace.this);
            setFocusableInTouchMode(true);
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        }
        /** Nothing is composed any more, also not in the box at the cursor. What is committed comes after this. */
        private void settle() {
            if (composing.isEmpty()) return;
            composing = "";
            surface.postEvent(PREEDIT, new byte[0]);
        }
        @Override public boolean onCheckIsTextEditor() { return true; }
        @Override public InputConnection onCreateInputConnection(EditorInfo info) {
            info.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            info.imeOptions = EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI
                    | EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
            settle();
            return new BaseInputConnection(this, false) {
                @Override public boolean commitText(CharSequence text, int cursor) {
                    boolean composed = !composing.isEmpty();
                    settle();
                    if ("\n".contentEquals(text)) { key(13); return true; }
                    return surface.postEvent(!composed && Clip.hasLines(text) ? PASTE : COMMIT, text.toString().getBytes(UTF_8));
                }
                @Override public boolean setComposingText(CharSequence text, int cursor) {
                    composing = text.toString();
                    return surface.postEvent(PREEDIT, composing.getBytes(UTF_8));
                }
                @Override public boolean finishComposingText() {
                    return composing.isEmpty() || commitText(composing, 1);
                }
                @Override public boolean deleteSurroundingText(int before, int after) {
                    for (int i = 0; i < Math.min(before, 256); i++) key(127);
                    return after == 0;
                }
            };
        }
        /** Gboard sees a key first, and keeps an Escape now and then. It is the keyboard's only while that composes. */
        @Override public boolean onKeyPreIme(int code, KeyEvent event) {
            if (code != KeyEvent.KEYCODE_ESCAPE || !composing.isEmpty()) return super.onKeyPreIme(code, event);
            return event.getAction() != KeyEvent.ACTION_DOWN || onKeyDown(code, event);
        }
        @Override public boolean onKeyDown(int code, KeyEvent event) {
            int named = namedKey(code);
            if (named != 0 || event.isMetaPressed() || event.isCtrlPressed() || event.isAltPressed()) {
                int value = named == 0 ? event.getUnicodeChar(0) : named;
                if (named == 0 && (event.isCtrlPressed() || event.isMetaPressed())) value = ChordKey.of(code, value);
                if (value <= 0) return super.onKeyDown(code, event);
                key(ChordKey.packed(value, event.isMetaPressed(), event.isCtrlPressed(), event.isAltPressed(), event.isShiftPressed(), event.getRepeatCount() > 0));
                return true;
            }
            int c = event.getUnicodeChar();
            if (c <= 0) return super.onKeyDown(code, event);
            return surface.postEvent(COMMIT, new String(Character.toChars(c)).getBytes(UTF_8));
        }
    }

    /** The codes of Blood's ui_host_abi.h, or 0 for a key that writes text. */
    static int namedKey(int code) {
        if (code >= KeyEvent.KEYCODE_F1 && code <= KeyEvent.KEYCODE_F12) return 0xf704 + code - KeyEvent.KEYCODE_F1;
        switch (code) {
            case KeyEvent.KEYCODE_DEL: return 127;
            case KeyEvent.KEYCODE_ENTER: return 13;
            case KeyEvent.KEYCODE_TAB: return 9;
            case KeyEvent.KEYCODE_ESCAPE: return 27;
            case KeyEvent.KEYCODE_DPAD_UP: return 0xf700;
            case KeyEvent.KEYCODE_DPAD_DOWN: return 0xf701;
            case KeyEvent.KEYCODE_DPAD_LEFT: return 0xf702;
            case KeyEvent.KEYCODE_DPAD_RIGHT: return 0xf703;
            case KeyEvent.KEYCODE_INSERT: return 0xf727;
            case KeyEvent.KEYCODE_FORWARD_DEL: return 0xf728;
            case KeyEvent.KEYCODE_MOVE_HOME: return 0xf729;
            case KeyEvent.KEYCODE_MOVE_END: return 0xf72b;
            case KeyEvent.KEYCODE_PAGE_UP: return 0xf72c;
            case KeyEvent.KEYCODE_PAGE_DOWN: return 0xf72d;
            default: return 0;
        }
    }
}
