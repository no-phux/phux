package dev.phux.phone;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.system.ErrnoException;
import android.system.OsConstants;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.webkit.WebView;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.json.JSONObject;
import java.io.File;
import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.UnknownHostException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

import static java.nio.charset.StandardCharsets.UTF_8;

public final class PhoneActivity extends Activity {
    static { System.loadLibrary("phux_rune_android"); }
    private static native byte[] pair(byte[] input, boolean confirmed);
    static native int dial(byte[] identity, boolean workspace);

    private static final String LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK";
    private static final ExecutorService worker = Executors.newSingleThreadExecutor();
    private Computers computers;
    private UsedLinks used;
    private Session session;
    private WebView page;
    private Workspace workspace;
    /** The shared phone workspace rather than the web terminal. On where the device can run it, until the person turns it off. */
    private boolean nativeView;
    private static final String CHOICES = "phone";
    private static final String NATIVE = "native_workspace";
    private AlertDialog review;
    private boolean enrolling;
    private Runnable answered;
    private int generation;
    private LinearLayout list;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        computers = new Computers(this);
        used = new UsedLinks(new File(getNoBackupFilesDir(), "used-links"));
        Intent intent = getIntent();
        String link = intent.getDataString();
        accept(link != null && used.has(link) ? new Intent() : intent);
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        if (!enrolling && Intent.ACTION_VIEW.equals(intent.getAction())) accept(intent);
    }

    private void accept(Intent intent) {
        setIntent(new Intent());
        String link = Intent.ACTION_VIEW.equals(intent.getAction()) ? intent.getDataString() : null;
        if (link == null) home("");
        else review(link);
    }

    private void screen(String title, String message) {
        generation++;
        if (review != null) review.dismiss();
        closePage();
        ScrollView scroll = new ScrollView(this);
        scroll.setFitsSystemWindows(true);
        list = new LinearLayout(this);
        list.setOrientation(LinearLayout.VERTICAL);
        int pad = Math.round(20 * getResources().getDisplayMetrics().density);
        list.setPadding(pad, pad, pad, pad);
        scroll.addView(list);
        setContentView(scroll);
        text(title, 28);
        if (!message.isEmpty()) text(message, 17);
    }

    private void text(String label, int size) {
        TextView view = new TextView(this);
        view.setTextSize(size);
        view.setText(label);
        list.addView(view);
    }

    private void button(String label, Runnable action) {
        Button button = new Button(this);
        button.setText(label);
        button.setAllCaps(false);
        button.setOnClickListener(v -> action.run());
        list.addView(button);
    }

    private void deliver(int turn, Runnable action) {
        runOnUiThread(() -> {
            if (turn == generation && !isFinishing() && !isDestroyed()) action.run();
        });
    }

    private void home(String message) {
        screen("Computers", message);
        int turn = generation;
        worker.execute(() -> {
            try {
                Computers.Listing saved = computers.list();
                deliver(turn, () -> show(saved));
            } catch (Exception error) {
                deliver(turn, () -> {
                    text("Couldn’t unlock saved computers. Unlock this phone and try again.", 17);
                    button("Try again", () -> home(""));
                });
            }
        });
    }

    private void show(Computers.Listing saved) {
        nativeView = false;
        if (Workspace.available(this)) {
            nativeView = getSharedPreferences(CHOICES, MODE_PRIVATE).getBoolean(NATIVE, true);
            CheckBox option = new CheckBox(this);
            option.setText("Native Blood workspace");
            option.setChecked(nativeView);
            option.setOnCheckedChangeListener((button, checked) -> {
                nativeView = checked;
                getSharedPreferences(CHOICES, MODE_PRIVATE).edit().putBoolean(NATIVE, checked).apply();
            });
            list.addView(option);
        }
        if (saved.cleanupPending) {
            text("Some old credentials still need to be removed. Unlock the phone and retry.", 17);
            button("Retry cleanup", () -> home(""));
        }
        for (int i = 0; i < saved.hosts.length(); i++) {
            JSONObject host = saved.hosts.optJSONObject(i);
            String endpoint = host.optString("endpoint");
            String label = host.isNull("name") ? endpoint : host.optString("name") + "\n" + endpoint;
            button(label, () -> reach(endpoint, () -> unlock(host)));
            button("Forget " + endpoint, () -> confirmForget(host));
        }
        text("Run phux pair --enroll on your computer, then open or paste the link here.", 17);
        button("Paste pairing link", this::paste);
    }

    private void paste() {
        ClipData clip = getSystemService(ClipboardManager.class).getPrimaryClip();
        CharSequence value = clip == null || clip.getItemCount() == 0 ? null : clip.getItemAt(0).getText();
        review(value == null ? "" : value.toString().trim());
    }

    private boolean mayReachLocal() {
        return Build.VERSION.SDK_INT < 37 || checkSelfPermission(LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED;
    }

    /** Dials, after asking for the local network if Android keeps this computer from the app without it. */
    private void reach(String endpoint, Runnable dial) {
        if (mayReachLocal()) { dial.run(); return; }
        screen("Connecting…", endpoint);
        int turn = generation;
        worker.execute(() -> {
            boolean withheld = withheld(Uri.parse(endpoint).getHost());
            deliver(turn, () -> {
                if (!withheld) { dial.run(); return; }
                answered = () -> { if (mayReachLocal()) dial.run(); else refused(endpoint, dial); };
                text("This computer is on your local network. Allow access to nearby devices to reach it.", 17);
                requestPermissions(new String[]{LOCAL_NETWORK}, turn);
            });
        });
    }

    // Only Android knows which addresses it counts as local: a private one
    // behind a VPN is not. It refuses a datagram to those that are.
    private static boolean withheld(String host) {
        if (host == null) return false;
        try (DatagramSocket socket = new DatagramSocket()) {
            for (InetAddress address : InetAddress.getAllByName(host)) {
                try {
                    socket.send(new DatagramPacket(new byte[0], 0, address, 9)); // discard
                } catch (IOException error) {
                    if (error.getCause() instanceof ErrnoException
                            && ((ErrnoException) error.getCause()).errno == OsConstants.EPERM) return true;
                }
            }
        } catch (UnknownHostException error) {
            return host.endsWith(".local"); // Android does not look these up without it either.
        } catch (IOException ignored) { }
        return false;
    }

    @Override public void onRequestPermissionsResult(int turn, String[] names, int[] results) {
        Runnable then = answered;
        answered = null;
        if (turn == generation && then != null) then.run();
    }

    private void refused(String endpoint, Runnable dial) {
        screen("phux can’t reach your local network", endpoint +
                " is on it. In this app’s settings, open Permissions and allow Nearby devices. Then try again.");
        button("Open settings", () -> startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                Uri.fromParts("package", getPackageName(), null))));
        button("Try again", () -> reach(endpoint, dial));
        button("Computers", () -> home(""));
    }

    private void unlock(JSONObject host) {
        screen("Opening computer…", host.optString("endpoint"));
        int turn = generation;
        worker.execute(() -> {
            try {
                JSONObject entry = computers.open(host);
                deliver(turn, () -> open(entry));
            } catch (Exception error) {
                deliver(turn, () -> {
                    screen("Couldn’t open " + host.optString("endpoint"),
                            "Unlock this phone and retry, or pair this computer again.");
                    button("Try again", () -> unlock(host));
                    button("Paste pairing link", this::paste);
                    button("Computers", () -> home(""));
                });
            }
        });
    }

    private void confirmForget(JSONObject host) {
        review = new AlertDialog.Builder(this).setTitle("Forget this computer?")
                .setMessage(host.optString("endpoint") +
                        "\n\nRemove its pairing from this phone? You’ll need a new link to reconnect.")
                .setNegativeButton("Cancel", null)
                .setPositiveButton("Forget", (dialog, which) -> forget(host)).show();
    }

    private void forget(JSONObject host) {
        screen("Forgetting computer…", "");
        int turn = generation;
        worker.execute(() -> {
            try {
                computers.forget(host);
                // home() retries interrupted cleanup and shows any remaining failure.
                deliver(turn, () -> home(""));
            } catch (Exception error) {
                deliver(turn, () -> home("Couldn’t verify removal. Check the list and try again."));
            }
        });
    }

    private void review(String link) {
        if (link.length() > 16384) { home("Pairing link too long."); return; }
        screen("Checking pairing link…", "");
        int turn = generation;
        worker.execute(() -> {
            try {
                byte[] request = pair(link.getBytes(UTF_8), false);
                JSONObject invite = new JSONObject(new String(request, UTF_8));
                String peer = invite.getString("peer");
                String code = invite.getString("code");
                String endpoint = invite.getJSONObject("configuration").getString("endpoint");
                deliver(turn, () -> {
                    review = new AlertDialog.Builder(this).setTitle("Pair with this computer?")
                            .setMessage(peer + "\n\nContinue only if you requested this pairing.")
                            .setPositiveButton("Pair", (d, i) -> reach(endpoint, () -> enroll(link, request, code)))
                            .setNegativeButton("Cancel", (d, i) -> home(""))
                            .setOnCancelListener(d -> home("")).show();
                });
            } catch (Exception error) {
                deliver(turn, () -> home("Invalid pairing link. Request a fresh link on your computer."));
            }
        });
    }

    private void enroll(String link, byte[] request, String code) {
        screen("Confirm on your computer", "Check that the code matches before approving.");
        text(code, 32);
        enrolling = true;
        int turn = generation;
        worker.execute(() -> {
            byte[] issued = pair(request, true);
            deliver(turn, () -> {
                if (issued != null) save(link, issued);
                else {
                    enrolling = false;
                    home("Pairing failed. Check your network and request a new link.");
                }
            });
        });
    }

    private void save(String link, byte[] issued) {
        screen("Saving computer…", "");
        int turn = generation;
        worker.execute(() -> {
            try {
                JSONObject entry = new JSONObject(new String(issued, UTF_8));
                boolean clean = computers.save(entry);
                try { used.add(link); }
                catch (IOException ignored) { } // The computer is saved. At worst the link is offered again.
                deliver(turn, () -> {
                    enrolling = false;
                    if (clean) open(entry);
                    else home("Pairing saved. Checking old credentials…");
                });
            } catch (Exception error) {
                deliver(turn, () -> {
                    screen("Couldn’t save this pairing", "Unlock your phone and try again.");
                    button("Try saving again", () -> save(link, issued));
                    button("Cancel", () -> { enrolling = false; home(""); });
                });
            }
        });
    }

    private void open(JSONObject entry) {
        generation++;
        if (nativeView && Workspace.supports(entry)) {
            workspace = new Workspace(this, entry, () -> home(""));
            setContentView(workspace.view);
            return;
        }
        session = new Session(this, entry.toString().getBytes(UTF_8));
        page = ShareActivity.local(this, session);
        // LocalPage returns a local 404 for every other request. The paired
        // page's CSP also forbids remote connections, including WebSockets.
        setContentView(ShareActivity.framed(this, page));
        page.loadUrl(Session.PAIRED + "paired.html");
    }

    private void closePage() {
        if (workspace != null) {
            workspace.close();
            workspace = null;
        }
        if (session == null) return;
        session.end();
        if (page.getParent() instanceof ViewGroup) ((ViewGroup) page.getParent()).removeView(page);
        page.destroy();
        page = null;
        session = null;
    }

    @Override public void onBackPressed() {
        if (workspace != null && workspace.back()) return;
        if (page != null || workspace != null) home("");
        else super.onBackPressed();
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        if (request == Workspace.ATTACH && workspace != null) workspace.picked(result == RESULT_OK ? data : null);
        else super.onActivityResult(request, result, data);
    }

    @Override public void onConfigurationChanged(Configuration phone) {
        if (workspace != null) workspace.look(phone);
        super.onConfigurationChanged(phone);
    }

    @Override protected void onPause() {
        if (workspace != null) workspace.save();
        super.onPause();
    }

    @Override protected void onDestroy() {
        generation++;
        closePage();
        if (review != null) review.dismiss();
        super.onDestroy();
    }
}
