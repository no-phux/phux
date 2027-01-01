package dev.phux.phone;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.StandardOpenOption;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.util.Base64;

import static java.nio.charset.StandardCharsets.UTF_8;

/**
 * The pairing links that this phone has paired by, one digest a line. When Android makes an activity
 * again it gives it the first intent once more, whatever setIntent said. After an update nothing else
 * tells that intent from a new one: there is no saved state and no flag.
 */
final class UsedLinks {
    private final File file;

    UsedLinks(File file) { this.file = file; }

    boolean has(String link) {
        try {
            return file.exists() && Files.readAllLines(file.toPath(), UTF_8).contains(digest(link));
        } catch (IOException error) {
            return false; // Asks about the link again, as for a new one.
        }
    }

    void add(String link) throws IOException {
        Files.write(file.toPath(), (digest(link) + "\n").getBytes(UTF_8),
                StandardOpenOption.CREATE, StandardOpenOption.APPEND);
    }

    private static String digest(String link) {
        try {
            return Base64.getEncoder().encodeToString(MessageDigest.getInstance("SHA-256").digest(link.getBytes(UTF_8)));
        } catch (GeneralSecurityException error) {
            throw new AssertionError(error);
        }
    }
}
