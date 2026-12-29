package dev.phux.phone;

import android.content.Context;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.AtomicFile;
import android.util.Base64;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.security.KeyStore;
import java.security.MessageDigest;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

import static java.nio.charset.StandardCharsets.UTF_8;

/** The encrypted list and keys change together. Called on the activity's serial worker. */
final class Computers {
    private static final String ALIAS = "dev.phux.phone.computers.v1";
    private static final byte[] DOMAIN = ALIAS.getBytes(UTF_8);
    private final AtomicFile file;
    private final Context context;

    Computers(Context context) {
        this.context = context.getApplicationContext();
        file = new AtomicFile(new File(context.getNoBackupFilesDir(), "computers.bin"));
    }

    private static SecretKey key(String alias, boolean create) throws Exception {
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

    private static byte[] open(String alias, byte[] aad, byte[] blob) throws Exception {
        if (blob.length < 29 || blob[0] != 1) throw new IOException();
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, key(alias, false), new GCMParameterSpec(128, blob, 1, 12));
        cipher.updateAAD(aad);
        return cipher.doFinal(blob, 13, blob.length - 13);
    }

    JSONArray load() throws Exception {
        if (file.getBaseFile().exists()) {
            return new JSONArray(new String(open(ALIAS, DOMAIN, file.readFully()), UTF_8));
        }
        return previous();
    }

    void save(JSONArray entries) throws Exception {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, key(ALIAS, true));
        cipher.updateAAD(DOMAIN);
        byte[] body = cipher.doFinal(entries.toString().getBytes(UTF_8));
        if (cipher.getIV().length != 12) throw new IOException();
        FileOutputStream out = file.startWrite();
        try {
            out.write(1);
            out.write(cipher.getIV());
            out.write(body);
            file.finishWrite(out);
        } catch (IOException error) {
            file.failWrite(out);
            throw error;
        }
        if (!entries.toString().equals(load().toString())) throw new IOException();
    }

    // Preserve old installs. Never replace an absent wrapping key or interpret
    // a failed authentication as an empty list.
    private JSONArray previous() throws Exception {
        File old = new File(context.getFilesDir(), "handset/computers.json");
        JSONArray entries = new JSONArray();
        if (!old.exists()) return entries;
        JSONObject index = new JSONObject(new String(Files.readAllBytes(old.toPath()), UTF_8));
        if (index.getInt("version") != 1) throw new IOException();
        JSONArray hosts = index.getJSONArray("computers");
        for (int i = 0; i < hosts.length(); i++) {
            JSONObject host = hosts.getJSONObject(i);
            String endpoint = host.getString("endpoint");
            byte[] hash = MessageDigest.getInstance("SHA-256").digest(endpoint.getBytes(UTF_8));
            StringBuilder tag = new StringBuilder();
            for (int j = 0; j < 16; j++) tag.append(String.format("%02x", hash[j]));
            byte[] secrets = previous("computer." + tag, "pairing");
            JSONObject data = new JSONObject(new String(secrets, UTF_8));
            host.put("token", data.opt("token")).put("chain_pem", data.getString("chain_pem"));
            byte[] der = previous("device-key." + host.getString("key_id"), "pkcs8");
            entries.put(new JSONObject().put("configuration", host)
                    .put("key", Base64.encodeToString(der, Base64.NO_WRAP)));
        }
        return entries;
    }

    private byte[] previous(String suffix, String account) throws Exception {
        byte[] service = ("sh.phux.rune.handset." + suffix).getBytes(UTF_8);
        byte[] name = account.getBytes(UTF_8);
        int flags = Base64.URL_SAFE | Base64.NO_PADDING | Base64.NO_WRAP;
        String id = "v1:" + Base64.encodeToString(service, flags) + ":" + Base64.encodeToString(name, flags);
        String encoded = context.getSharedPreferences("dev.rune.credentials.v1", 0).getString(id, null);
        if (encoded == null || encoded.length() > 87420) throw new IOException();
        byte[] domain = "rune:credentials:android:aad:v1\0".getBytes(UTF_8);
        byte[] aad = ByteBuffer.allocate(domain.length + 8 + service.length + name.length)
                .put(domain).putInt(service.length).put(service).putInt(name.length).put(name).array();
        return open("dev.rune.credentials.aes256gcm.v1", aad, Base64.decode(encoded, Base64.NO_WRAP));
    }
}
