package dev.phux.phone;

import android.app.Activity;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.system.Os;
import android.system.OsConstants;
import android.util.Base64;
import android.webkit.WebMessage;
import android.webkit.WebMessagePort;
import android.webkit.WebView;

import java.io.DataInputStream;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.nio.ByteBuffer;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;

/** One WebView, one target. A redial invalidates all events from its predecessor. */
final class Session extends ShareActivity.LocalPage {
    /** "refu", where a frame has its length: the bridge says in place of the first one that this phone is refused. */
    private static final int REFUSED = 0x72656675;
    private final Activity activity;
    private final byte[] identity;
    private final ExecutorService writes = new ThreadPoolExecutor(1, 1, 0, TimeUnit.SECONDS,
            new ArrayBlockingQueue<>(128));
    private final ExecutorService reads = Executors.newSingleThreadExecutor();
    private WebMessagePort port;
    private Connection current;
    private boolean ended;

    Session(Activity activity, byte[] identity) {
        super(activity.getAssets(), null);
        this.activity = activity;
        this.identity = identity;
    }

    @Override public void onPageStarted(WebView page, String url, android.graphics.Bitmap icon) {
        disconnect();
        if (port != null) port.close();
        port = null;
    }

    @Override public void onPageFinished(WebView page, String url) {
        // WebView can report completion twice for one document. paired.ts
        // accepts only the first port; replacing it silently strands the page.
        if (ended || port != null || !(PAIRED + "paired.html").equals(url)) return;
        WebMessagePort[] ports = page.createWebMessageChannel();
        port = ports[0];
        port.setWebMessageCallback(new WebMessagePort.WebMessageCallback() {
            @Override public void onMessage(WebMessagePort source, WebMessage message) {
                if (!ended && ports[0] == port) handle(message.getData());
            }
        });
        page.postWebMessage(new WebMessage("way", new WebMessagePort[]{ports[1]}), Uri.parse(PAIRED));
    }

    private void handle(String message) {
        int split = message.indexOf(':');
        if (split < 1 || split > 12) return;
        String prefix = message.substring(0, split + 1);
        String data = message.substring(split + 1);
        if (data.equals("dial")) {
            disconnect();
            current = new Connection(prefix);
            current.submit(current::dial);
            return;
        }
        Connection c = current;
        if (c == null || !c.prefix.equals(prefix)) return;
        if (data.equals("close")) disconnect();
        else if (data.equals("next")) c.read();
        else c.submit(() -> c.send(data));
    }

    void end() {
        ended = true;
        disconnect();
        if (port != null) port.close();
        writes.shutdownNow();
        reads.shutdownNow();
    }

    private void disconnect() {
        if (current != null) current.stop();
        current = null;
    }

    private final class Connection {
        final String prefix;
        ParcelFileDescriptor socket;
        DataInputStream in;
        FileOutputStream out;
        boolean reading;
        volatile boolean stopped;

        Connection(String prefix) { this.prefix = prefix; }

        void submit(Runnable task) {
            try {
                writes.execute(() -> { if (!stopped) task.run(); });
            } catch (RejectedExecutionException full) {
                failed();
            }
        }

        void dial() {
            int fd = PhoneActivity.dial(identity, false);
            if (fd < 0) { failed(); return; }
            ParcelFileDescriptor opened = ParcelFileDescriptor.adoptFd(fd);
            activity.runOnUiThread(() -> {
                socket = opened;
                if (stopped) { stop(); return; }
                in = new DataInputStream(new FileInputStream(socket.getFileDescriptor()));
                out = new FileOutputStream(socket.getFileDescriptor());
                post("open");
                read();
            });
        }

        void post(String data) { port.postMessage(new WebMessage(prefix + data)); }

        void send(String data) {
            try {
                byte[] frame = Base64.decode(data, Base64.NO_WRAP);
                if (frame.length < 5 || frame.length > 16777220 ||
                        ByteBuffer.wrap(frame).getInt() != frame.length - 4) { failed(); return; }
                out.write(frame);
            } catch (Exception error) { failed(); }
        }

        // Only one outstanding frame, even when WebView is suspended.
        void read() {
            if (reading || in == null) return;
            reading = true;
            reads.execute(() -> {
                try {
                    int size = in.readInt();
                    if (size == REFUSED) { ended("refused"); return; }
                    if (size < 1 || size > 16777216) { failed(); return; }
                    byte[] frame = ByteBuffer.allocate(4 + size).putInt(size).array();
                    in.readFully(frame, 4, size);
                    String encoded = Base64.encodeToString(frame, Base64.NO_WRAP);
                    activity.runOnUiThread(() -> {
                        if (stopped) return;
                        reading = false;
                        post(encoded);
                    });
                } catch (Exception error) { failed(); }
            });
        }

        void failed() { ended("closed"); }

        void ended(String how) {
            activity.runOnUiThread(() -> {
                if (stopped) return;
                post(how);
                disconnect();
            });
        }

        void stop() {
            stopped = true;
            if (socket == null) return;
            try { Os.shutdown(socket.getFileDescriptor(), OsConstants.SHUT_RDWR); }
            catch (Exception ignored) { }
            try { socket.close(); } catch (Exception ignored) { }
        }
    }
}
