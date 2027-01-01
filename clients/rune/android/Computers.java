package dev.phux.phone;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.KeyStore;
import java.security.MessageDigest;
import java.util.Base64;
import java.util.HashSet;
import java.util.Set;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

import static java.nio.charset.StandardCharsets.UTF_8;

/** All operations run on the activity's serial worker. Only open() reads legacy secrets. */
final class Computers {
    private static final String ALIAS = "dev.phux.phone.computers.v1";
    private static final String OLD_ALIAS = "dev.rune.credentials.aes256gcm.v1";
    private static final byte[] DOMAIN = ALIAS.getBytes(UTF_8);
    private final File file;
    private final File old;
    private final Vault vault;

    interface Vault {
        SecretKey key(String alias, boolean create) throws Exception;
        String read(String id);
        void remove(Set<String> ids) throws IOException;
    }

    private static final class AndroidVault implements Vault {
        private final SharedPreferences preferences;

        AndroidVault(Context context) {
            preferences = context.getSharedPreferences("dev.rune.credentials.v1", 0);
        }

        public String read(String id) { return preferences.getString(id, null); }

        public void remove(Set<String> ids) throws IOException {
            SharedPreferences.Editor edit = preferences.edit();
            for (String id : ids) edit.remove(id);
            // A failed commit may still change Android's in-memory map. Force
            // another disk write on retry even if the entries already look gone.
            edit.putString("phux.cleanup", java.util.UUID.randomUUID().toString());
            if (!edit.commit()) throw new IOException();
        }

        public SecretKey key(String alias, boolean create) throws Exception {
            KeyStore store = KeyStore.getInstance("AndroidKeyStore");
            store.load(null);
            if (store.containsAlias(alias)) return (SecretKey) store.getKey(alias, null);
            if (!create) throw new IOException();
            KeyGenerator generator = KeyGenerator.getInstance("AES", "AndroidKeyStore");
            generator.init(new KeyGenParameterSpec.Builder(alias,
                    KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                    .setKeySize(256).setBlockModes("GCM").setEncryptionPaddings("NoPadding").build());
            return generator.generateKey();
        }
    }

    Computers(Context context) {
        this(new File(context.getNoBackupFilesDir(), "computers.bin"),
                new File(context.getFilesDir(), "handset/computers.json"),
                new AndroidVault(context.getApplicationContext()));
    }

    Computers(File file, File old, Vault vault) {
        this.file = file;
        this.old = old;
        this.vault = vault;
    }

    private byte[] decrypt(String alias, byte[] aad, byte[] blob) throws Exception {
        if (blob.length < 29 || blob[0] != 1) throw new IOException();
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, vault.key(alias, false), new GCMParameterSpec(128, blob, 1, 12));
        cipher.updateAAD(aad);
        return cipher.doFinal(blob, 13, blob.length - 13);
    }

    private static void replace(File destination, byte[] bytes) throws IOException {
        File staged = new File(destination + ".new");
        try {
            try (FileOutputStream out = new FileOutputStream(staged)) {
                out.write(bytes);
                out.getFD().sync();
            }
            Files.move(staged.toPath(), destination.toPath(), StandardCopyOption.ATOMIC_MOVE,
                    StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(staged.toPath());
        }
    }

    private void commit(JSONArray entries) throws Exception {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, vault.key(ALIAS, Files.notExists(file.toPath())));
        cipher.updateAAD(DOMAIN);
        byte[] body = cipher.doFinal(entries.toString().getBytes(UTF_8));
        if (cipher.getIV().length != 12) throw new IOException();
        replace(file, ByteBuffer.allocate(13 + body.length).put((byte) 1)
                .put(cipher.getIV()).put(body).array());
        if (!entries.toString().equals(current().toString())) throw new IOException();
    }

    private JSONArray current() throws Exception {
        byte[] plain = decrypt(ALIAS, DOMAIN, Files.readAllBytes(file.toPath()));
        return new JSONArray(new String(plain, UTF_8));
    }

    private JSONArray previous() throws Exception {
        if (Files.notExists(old.toPath())) return new JSONArray();
        JSONObject index = new JSONObject(new String(Files.readAllBytes(old.toPath()), UTF_8));
        if (index.getInt("version") != 1) throw new IOException();
        return index.getJSONArray("computers");
    }

    // Previous releases used AtomicFile, which can leave a backup during a write.
    private JSONArray records() throws Exception {
        File backup = new File(file + ".bak");
        if (backup.exists() && Files.notExists(file.toPath()))
            Files.move(backup.toPath(), file.toPath(), StandardCopyOption.ATOMIC_MOVE);
        if (!Files.notExists(file.toPath())) {
            JSONArray entries = current();
            Files.deleteIfExists(backup.toPath());
            return entries;
        }
        JSONArray hosts = previous();
        JSONArray entries = new JSONArray();
        for (int i = 0; i < hosts.length(); i++) {
            JSONObject host = hosts.getJSONObject(i);
            entries.put(new JSONObject().put("configuration", host).put("legacy", true));
        }
        return entries;
    }

    private static JSONObject host(JSONObject entry) throws Exception {
        JSONObject host = entry.getJSONObject("configuration");
        required(host, "endpoint");
        return host;
    }

    private JSONArray checked() throws Exception {
        JSONArray entries = records();
        Set<String> seen = new HashSet<>();
        for (int i = 0; i < entries.length(); i++) {
            String endpoint = host(entries.getJSONObject(i)).getString("endpoint");
            if (!seen.add(endpoint)) throw new IOException();
        }
        return entries;
    }

    static final class Listing {
        final JSONArray hosts = new JSONArray();
        boolean cleanupPending;
    }

    Listing list() throws Exception {
        JSONArray entries = checked();
        Listing result = new Listing();
        for (int i = 0; i < entries.length(); i++) {
            JSONObject host = host(entries.getJSONObject(i));
            result.hosts.put(new JSONObject().put("endpoint", host.getString("endpoint"))
                    .put("name", host.opt("name")).put("key_id", host.opt("key_id")));
        }
        result.cleanupPending = !cleanup(entries);
        return result;
    }

    private static boolean matches(JSONObject host, JSONObject selected) throws Exception {
        return host.getString("endpoint").equals(selected.getString("endpoint"))
                && host.optString("key_id").equals(selected.optString("key_id"));
    }

    JSONObject open(JSONObject selected) throws Exception {
        JSONArray entries = checked();
        for (int i = 0; i < entries.length(); i++) {
            JSONObject entry = entries.getJSONObject(i);
            JSONObject host = host(entry);
            if (!matches(host, selected)) continue;
            if (entry.optBoolean("legacy")) return unlock(host);
            validate(entry);
            return entry;
        }
        throw new IOException();
    }

    private static String required(JSONObject object, String field) throws Exception {
        Object value = object.get(field);
        if (!(value instanceof String) || ((String) value).isEmpty()) throw new IOException();
        return (String) value;
    }

    private static JSONObject validate(JSONObject issued) throws Exception {
        JSONObject fresh = host(issued);
        required(issued, "key");
        required(fresh, "chain_pem");
        required(fresh, "key_id");
        if (issued.has("legacy")) throw new IOException();
        return fresh;
    }

    // The same address, or an earlier pairing of the same computer: its
    // authority, which no other has, under the same name.
    private static boolean replaces(JSONObject fresh, JSONObject host) throws Exception {
        if (host.getString("endpoint").equals(fresh.getString("endpoint"))) return true;
        String authority = fresh.optString("authority_ca");
        return !authority.isEmpty() && authority.equals(host.optString("authority_ca"))
                && fresh.has("name") && fresh.optString("name").equals(host.optString("name"));
    }

    boolean save(JSONObject issued) throws Exception {
        JSONObject fresh = validate(issued);
        JSONArray entries = checked();
        JSONArray next = new JSONArray().put(issued);
        for (int i = 0; i < entries.length(); i++) {
            JSONObject entry = entries.getJSONObject(i);
            if (!replaces(fresh, host(entry))) next.put(entry);
        }
        commit(next);
        return cleanup(next);
    }

    boolean forget(JSONObject selected) throws Exception {
        JSONArray entries = checked();
        JSONArray next = new JSONArray();
        for (int i = 0; i < entries.length(); i++) {
            JSONObject entry = entries.getJSONObject(i);
            if (!matches(host(entry), selected)) next.put(entry);
        }
        if (entries.length() == next.length()) throw new IOException();
        commit(next);
        return cleanup(next);
    }

    // The encrypted list is authoritative even when empty. An obsolete public
    // record is also the retry log: remove its preferences before retiring it.
    private boolean cleanup(JSONArray entries) {
        if (!file.exists()) return true;
        try {
            JSONArray hosts = previous();
            Set<String> keptKeys = new HashSet<>();
            Set<String> retained = new HashSet<>();
            for (int i = 0; i < entries.length(); i++) {
                JSONObject live = host(entries.getJSONObject(i));
                keptKeys.add(live.optString("key_id"));
                retained.add(pair(live));
            }
            retire(hosts, keptKeys, retained);
            return true;
        } catch (Exception unavailable) {
            return false;
        }
    }

    private static String pair(JSONObject host) throws Exception {
        return host.optString("key_id") + ":" + host.getString("endpoint");
    }

    private void retire(JSONArray hosts, Set<String> keptKeys, Set<String> retained) throws Exception {
        JSONArray keep = new JSONArray();
        Set<String> remove = new HashSet<>();
        for (int i = 0; i < hosts.length(); i++) {
            JSONObject host = hosts.getJSONObject(i);
            if (retained.contains(pair(host))) {
                keep.put(host);
                continue;
            }
            remove.add(id(computer(host), "pairing"));
            String key = host.getString("key_id");
            if (!keptKeys.contains(key)) remove.add(id("device-key." + key, "pkcs8"));
        }
        if (remove.isEmpty()) return;
        vault.remove(remove);
        JSONObject index = new JSONObject().put("version", 1).put("computers", keep);
        replace(old, index.toString().getBytes(UTF_8));
    }

    private static String computer(JSONObject host) throws Exception {
        byte[] hash = MessageDigest.getInstance("SHA-256").digest(host.getString("endpoint").getBytes(UTF_8));
        StringBuilder tag = new StringBuilder("computer.");
        for (int i = 0; i < 16; i++) tag.append(String.format("%02x", hash[i]));
        return tag.toString();
    }

    private static byte[] service(String suffix) {
        return ("sh.phux.rune.handset." + suffix).getBytes(UTF_8);
    }

    private static String id(String suffix, String account) {
        Base64.Encoder url = Base64.getUrlEncoder().withoutPadding();
        return "v1:" + url.encodeToString(service(suffix)) + ":" + url.encodeToString(account.getBytes(UTF_8));
    }

    private JSONObject unlock(JSONObject host) throws Exception {
        byte[] secrets = previous(computer(host), "pairing");
        JSONObject data = new JSONObject(new String(secrets, UTF_8));
        host.put("token", data.opt("token")).put("chain_pem", data.getString("chain_pem"));
        byte[] der = previous("device-key." + host.getString("key_id"), "pkcs8");
        return new JSONObject().put("configuration", host).put("key", Base64.getEncoder().encodeToString(der));
    }

    private byte[] previous(String suffix, String account) throws Exception {
        byte[] service = service(suffix);
        byte[] name = account.getBytes(UTF_8);
        String encoded = vault.read(id(suffix, account));
        if (encoded == null || encoded.length() > 87420) throw new IOException();
        byte[] domain = "rune:credentials:android:aad:v1\0".getBytes(UTF_8);
        byte[] aad = ByteBuffer.allocate(domain.length + 8 + service.length + name.length)
                .put(domain).putInt(service.length).put(service).putInt(name.length).put(name).array();
        return decrypt(OLD_ALIAS, aad, Base64.getDecoder().decode(encoded));
    }
}
