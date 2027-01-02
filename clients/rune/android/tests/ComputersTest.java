package dev.phux.phone;

import android.view.KeyEvent;

import org.json.JSONArray;
import org.json.JSONObject;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.IOException;
import java.math.BigInteger;
import java.nio.file.Files;
import java.security.MessageDigest;
import java.util.Base64;
import java.util.HashMap;
import java.util.Map;
import java.util.Set;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import static java.nio.charset.StandardCharsets.UTF_8;

/** Real files, legacy wire format, JSON and AES-GCM. Only Android services are in memory. */
public final class ComputersTest implements Computers.Vault {
    private final Map<String, String> prefs = new HashMap<>();
    private final SecretKey previous = KeyGenerator.getInstance("AES").generateKey();
    private SecretKey current;
    private boolean locked;
    private boolean failDelete;
    private final File file;
    private final File old;
    private final JSONObject a = host("a", "0011");
    private final JSONObject b = host("b", "0011");
    private final JSONObject c = host("c", "2233");

    public SecretKey key(String alias, boolean create) throws IOException {
        if (alias.equals("dev.rune.credentials.aes256gcm.v1")) {
            assert !create;
            if (locked) throw new IOException();
            return previous;
        }
        assert alias.equals("dev.phux.phone.computers.v1");
        if (current == null && !create) throw new IOException();
        if (current == null) current = generate();
        return current;
    }

    private static SecretKey generate() {
        try { return KeyGenerator.getInstance("AES").generateKey(); }
        catch (Exception e) { throw new AssertionError(e); }
    }

    public String read(String id) { return prefs.get(id); }

    public void remove(Set<String> ids) throws IOException {
        if (failDelete) throw new IOException();
        prefs.keySet().removeAll(ids);
    }

    private static JSONObject host(String name, String key) throws Exception {
        return new JSONObject().put("endpoint", "quic://" + name + ":8788").put("key_id", key);
    }

    private static JSONObject fresh(String name) throws Exception {
        return new JSONObject().put("configuration", host(name, "abcd").put("chain_pem", "new-chain"))
                .put("key", "new-key");
    }

    private static String address(JSONObject host) throws Exception {
        byte[] digest = MessageDigest.getInstance("SHA-256").digest(host.getString("endpoint").getBytes(UTF_8));
        return "computer." + String.format("%064x", new BigInteger(1, digest)).substring(0, 32);
    }

    private static String id(String suffix) {
        Base64.Encoder encoder = Base64.getUrlEncoder().withoutPadding();
        String account = suffix.startsWith("computer.") ? "pairing" : "pkcs8";
        return "v1:" + encoder.encodeToString(("sh.phux.rune.handset." + suffix).getBytes(UTF_8))
                + ":" + encoder.encodeToString(account.getBytes(UTF_8));
    }

    private void seal(String suffix, String account, String data) throws Exception {
        ByteArrayOutputStream aad = new ByteArrayOutputStream();
        DataOutputStream out = new DataOutputStream(aad);
        out.writeBytes("rune:credentials:android:aad:v1\0");
        for (String field : new String[]{"sh.phux.rune.handset." + suffix, account}) {
            out.writeInt(field.length());
            out.writeBytes(field);
        }
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, previous);
        cipher.updateAAD(aad.toByteArray());
        ByteArrayOutputStream blob = new ByteArrayOutputStream();
        blob.write(1);
        blob.write(cipher.getIV());
        blob.write(cipher.doFinal(data.getBytes(UTF_8)));
        prefs.put(id(suffix), Base64.getEncoder().encodeToString(blob.toByteArray()));
    }

    private ComputersTest(File root) throws Exception {
        File dir = Files.createTempDirectory(root.toPath(), "case").toFile();
        file = new File(dir, "computers.bin");
        old = new File(dir, "computers.json");
        JSONObject index = new JSONObject().put("version", 1).put("last", a.getString("endpoint"))
                .put("computers", new JSONArray().put(a).put(b).put(c));
        Files.write(old.toPath(), index.toString().getBytes(UTF_8));
        for (JSONObject host : new JSONObject[]{a, b, c}) {
            seal(address(host), "pairing", "{\"chain_pem\":\"old-chain\",\"token\":\"old-token\"}");
            seal("device-key." + host.getString("key_id"), "pkcs8", "old-key");
        }
    }

    private Computers app() { return new Computers(file, old, this); }
    private interface Action { void run() throws Exception; }

    private static void fails(Action action) {
        try { action.run(); }
        catch (Exception expected) { return; }
        throw new AssertionError("unexpected success");
    }

    private void isolatedRetry() throws Exception {
        String bad = id(address(a));
        String saved = prefs.remove(bad);
        assert app().list().hosts.length() == 3;
        fails(() -> app().open(a));
        assert app().open(b).getJSONObject("configuration").getString("token").equals("old-token");
        prefs.put(bad, prefs.get(id(address(b))));
        fails(() -> app().open(a)); // swapped ciphertext
        locked = true;
        assert app().save(fresh("d"));
        prefs.put(bad, saved);
        fails(() -> app().open(a));
        assert app().list().hosts.length() == 4;
        locked = false;
        assert app().open(a).getString("key").equals("b2xkLWtleQ==");
        assert !app().list().hosts.toString().contains("old-token");
        assert !new String(Files.readAllBytes(file.toPath()), UTF_8).contains("new-key");
    }

    private void replaceAndForget() throws Exception {
        prefs.put(id(address(a)), "invalid");
        assert app().save(fresh("a"));
        fails(() -> app().forget(a)); // stale confirmation must not delete a replacement
        assert !prefs.containsKey(id(address(a)));
        assert prefs.containsKey(id("device-key.0011"));
        assert app().open(b).has("key");
        assert app().forget(b);
        assert !prefs.containsKey(id("device-key.0011"));
        assert !prefs.containsKey(id(address(b)));
        assert app().open(host("a", "abcd")).getString("key").equals("new-key");
        assert app().forget(host("a", "abcd"));
        assert app().forget(c);
        assert prefs.isEmpty();
        assert app().list().hosts.length() == 0;
        Files.delete(file.toPath());
        assert app().list().hosts.length() == 0;
    }

    private static JSONObject called(String endpoint, String authority) throws Exception {
        JSONObject issued = fresh(endpoint);
        issued.getJSONObject("configuration").put("name", "mini").put("authority_ca", authority);
        return issued;
    }

    private void pairedAgain() throws Exception {
        assert app().save(called("old", "sha256:aa"));
        assert app().save(called("other", "sha256:bb"));
        assert app().list().hosts.length() == 5;
        assert app().save(called("new", "sha256:aa"));
        assert app().list().hosts.length() == 5;
        fails(() -> app().open(host("old", "abcd")));
        assert app().open(host("other", "abcd")).has("key"); // the same name, another computer
    }

    private void retryCleanup() throws Exception {
        failDelete = true;
        assert !app().forget(c);
        assert app().list().cleanupPending;
        assert app().list().hosts.length() == 2;
        fails(() -> app().open(c));
        assert app().open(a).has("key");
        failDelete = false;
        assert !app().list().cleanupPending;
        assert !prefs.containsKey(id(address(c)));
        assert !prefs.containsKey(id("device-key.2233"));
        assert app().list().hosts.length() == 2;
    }

    private void interrupted() throws Exception {
        File staged = new File(file + ".new");
        Files.createDirectory(staged.toPath());
        fails(() -> app().forget(a));
        assert prefs.containsKey(id(address(a)));
        assert app().open(a).has("key");
        assert app().save(fresh("d"));
        byte[] blob = Files.readAllBytes(file.toPath());
        blob[blob.length - 1] ^= 1;
        Files.write(file.toPath(), blob);
        fails(() -> app().list());
        fails(() -> app().save(fresh("a")));
        fails(() -> app().forget(b));
        assert prefs.containsKey(id(address(b)));
        assert java.util.Arrays.equals(blob, Files.readAllBytes(file.toPath()));
        current = null;
        fails(() -> app().list());
        assert current == null;
    }

    private void lockedForgetAndInterruptedIndex() throws Exception {
        locked = true;
        prefs.remove(id("device-key.2233"));
        File staged = new File(old + ".new");
        Files.createDirectory(staged.toPath());
        assert !app().forget(c);
        assert !prefs.containsKey(id(address(c)));
        assert !app().list().cleanupPending;
        assert app().list().hosts.length() == 2;
        locked = false;
        assert app().open(b).has("key");
        File backup = new File(file + ".bak");
        Files.copy(file.toPath(), backup.toPath());
        assert app().forget(b);
        assert !backup.exists();
        assert app().list().hosts.length() == 1;
        fails(() -> app().open(c));
        fails(() -> app().open(b));
    }

    private void failedReplacementKeepsOriginal() throws Exception {
        JSONObject issued = fresh("a");
        JSONObject invalid = fresh("a").put("key", JSONObject.NULL);
        fails(() -> app().save(invalid));
        assert app().save(fresh("d"));
        byte[] before = Files.readAllBytes(file.toPath());
        Files.createDirectory(new File(file + ".new").toPath());
        fails(() -> app().save(issued));
        assert java.util.Arrays.equals(before, Files.readAllBytes(file.toPath()));
        assert app().open(a).getString("key").equals("b2xkLWtleQ==");
        assert prefs.containsKey(id(address(a)));
        assert app().save(issued);
        assert app().list().hosts.length() == 4;
        assert app().open(host("a", "abcd")).getString("key").equals("new-key");
    }

    /** Android gives a remade activity its first intent again, also after another computer was paired. */
    private static void usedLinksOutliveTheApp(File root) throws Exception {
        File file = new File(root, "used-links");
        String first = "phux://connect?quic=quic://a:8788#enroll=1", second = first + "2";
        assert !new UsedLinks(file).has(first) : "a new link is not offered";
        new UsedLinks(file).add(first);
        assert !new UsedLinks(file).has(second) : "a new link is not offered";
        new UsedLinks(file).add(second);
        assert new UsedLinks(file).has(first) && new UsedLinks(file).has(second) : "a used link is offered again";
        assert !new String(Files.readAllBytes(file.toPath()), UTF_8).contains("enroll") : "a link is kept in clear";
    }

    private static java.lang.reflect.Field field(Object of, String name) throws Exception {
        java.lang.reflect.Field field = of.getClass().getDeclaredField(name);
        field.setAccessible(true);
        return field;
    }

    /** Gboard kept some of the Escapes that it saw. It gets one only to end what it composes. And it wrote ㅊ for
     *  Control-C: a letter is asked what is held with it, and no other key is. */
    private static void escapeIsTakenBeforeTheKeyboard() throws Exception {
        java.lang.reflect.Field raw = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        raw.setAccessible(true);
        sun.misc.Unsafe unsafe = (sun.misc.Unsafe) raw.get(null);
        android.view.View editor =
                (android.view.View) unsafe.allocateInstance(Class.forName("dev.phux.phone.Workspace$Editor"));
        KeyEvent press = (KeyEvent) unsafe.allocateInstance(KeyEvent.class);
        field(editor, "composing").set(editor, "");
        assert taken(editor, KeyEvent.KEYCODE_ESCAPE, press) : "Escape goes to the keyboard app";
        for (int code : new int[] {KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_ALT_LEFT, KeyEvent.KEYCODE_1, KeyEvent.KEYCODE_DEL})
            assert !taken(editor, code, press) : "key " + code + " passes the keyboard app by";
        for (int code : new int[] {KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_C, KeyEvent.KEYCODE_Z})
            assert taken(editor, code, press) : "letter " + code + " goes to the keyboard app, whatever is held";
        field(editor, "composing").set(editor, "ni");
        assert !taken(editor, KeyEvent.KEYCODE_ESCAPE, press) : "Escape cannot end what is composed";
        copyModeIsTakenWhereItIsACommand(unsafe, editor, press);
    }

    /** The keyboard app changes its language at Control-Shift-Space, which opens Copy Mode. The editor asks that key
     *  what is held with it once the app says that it is a command's, and no more when somebody gave the command
     *  another key. */
    private static void copyModeIsTakenWhereItIsACommand(sun.misc.Unsafe unsafe, android.view.View editor, KeyEvent press) throws Exception {
        Object workspace = unsafe.allocateInstance(Workspace.class);
        field(workspace, "editor").set(workspace, editor);
        java.lang.reflect.Method dispatch = Workspace.class.getDeclaredMethod("dispatch", JSONObject.class);
        dispatch.setAccessible(true);
        dispatch.invoke(workspace, new JSONObject().put("what", "first").put("text", "ctrl-shift-space"));
        assert taken(editor, KeyEvent.KEYCODE_SPACE, press) : "Control-Shift-Space, a command's key, goes to the keyboard app";
        dispatch.invoke(workspace, new JSONObject().put("what", "first").put("text", ""));
        assert !taken(editor, KeyEvent.KEYCODE_SPACE, press) : "Space with no command on it passes the keyboard app by";
    }

    /** Whether the editor looks at the press itself. Either way android.jar ends it with a stub: of the press, or of View. */
    private static boolean taken(android.view.View editor, int code, KeyEvent press) {
        try { editor.onKeyPreIme(code, press); }
        catch (RuntimeException stub) { return stub.getStackTrace()[0].getClassName().equals("android.view.KeyEvent"); }
        throw new AssertionError("android.jar has an implementation");
    }

    /** The keys of a hardware keyboard that write no text, against UI_KEY_* in Blood's ui_host_abi.h. */
    private static void hardwareKeys() {
        int[][] keys = {{KeyEvent.KEYCODE_MOVE_HOME, 0xf729}, {KeyEvent.KEYCODE_MOVE_END, 0xf72b},
            {KeyEvent.KEYCODE_PAGE_UP, 0xf72c}, {KeyEvent.KEYCODE_PAGE_DOWN, 0xf72d},
            {KeyEvent.KEYCODE_FORWARD_DEL, 0xf728}, {KeyEvent.KEYCODE_INSERT, 0xf727},
            {KeyEvent.KEYCODE_F1, 0xf704}, {KeyEvent.KEYCODE_F12, 0xf70f},
            {KeyEvent.KEYCODE_DEL, 127}, {KeyEvent.KEYCODE_DPAD_RIGHT, 0xf703}};
        for (int[] key : keys) assert ChordKey.namedKey(key[0]) == key[1] : "key code " + key[0];
        // These write text: a colon with Shift is what the layout says.
        for (int code : new int[]{KeyEvent.KEYCODE_SEMICOLON, KeyEvent.KEYCODE_SLASH, KeyEvent.KEYCODE_LEFT_BRACKET, KeyEvent.KEYCODE_A})
            assert ChordKey.namedKey(code) == 0 : code;
        assert ChordKey.packed(0xf701, false, false, false, false, true) == 0x10f701 : "a held arrow repeats";
        assert ChordKey.packed('c', false, true, false, false, false) == 0x80063 : "Control-C";
        assert ChordKey.packed('k', true, false, false, false, false) == 0x1006b : "Command-K, from Meta";
        assert ChordKey.packed(0xf708, false, false, true, true, false) == 0x6f708 : "Alt-Shift-F5";
        // The key, what a layout writes on it, and what a chord with it is.
        int[][] chords = {{KeyEvent.KEYCODE_C, 'ㅊ', 'c'}, {KeyEvent.KEYCODE_C, 'с', 'c'}, {KeyEvent.KEYCODE_K, 'κ', 'k'},
            {KeyEvent.KEYCODE_Q, '/', 'q'}, {KeyEvent.KEYCODE_LEFT_BRACKET, 'х', '['}, {KeyEvent.KEYCODE_1, '١', '1'},
            {KeyEvent.KEYCODE_C, 'c', 'c'}, {KeyEvent.KEYCODE_COMMA, ',', ','}, {KeyEvent.KEYCODE_SLASH, '.', '.'},
            {KeyEvent.KEYCODE_CTRL_LEFT, 0, 0}};
        for (int[] chord : chords)
            assert ChordKey.of(chord[0], chord[1]) == chord[2] : "chord of key " + chord[0] + " that writes " + chord[1];
    }

    public static void main(String[] args) throws Exception {
        File root = new File(args[0]);
        usedLinksOutliveTheApp(root);
        escapeIsTakenBeforeTheKeyboard();
        hardwareKeys();
        new ComputersTest(root).isolatedRetry();
        new ComputersTest(root).replaceAndForget();
        new ComputersTest(root).pairedAgain();
        new ComputersTest(root).retryCleanup();
        new ComputersTest(root).interrupted();
        new ComputersTest(root).lockedForgetAndInterruptedIndex();
        new ComputersTest(root).failedReplacementKeepsOriginal();
        assert ShareActivity.isWeb("https://example.org/doc") && ShareActivity.isWeb("http://box.test:3000");
        for (String url : new String[]{"intent://x#Intent;end", "file:///data", "javascript:1", "phux://connect", "about:blank"})
            assert !ShareActivity.isWeb(url) : url;
        System.out.println("Computer migration, retry, replacement, forgetting and atomicity passed");
    }
}
