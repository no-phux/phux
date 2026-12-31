package dev.phux.phone;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.os.Bundle;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.webkit.WebView;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.json.JSONObject;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

import static java.nio.charset.StandardCharsets.UTF_8;

public final class PhoneActivity extends Activity {
    static { System.loadLibrary("phux_rune_android"); }
    private static native byte[] pair(byte[] input, boolean confirmed);
    static native int dial(byte[] identity, boolean workspace);

    private static final ExecutorService worker = Executors.newSingleThreadExecutor();
    private Computers computers;
    private Session session;
    private WebView page;
    private Workspace workspace;
    private boolean nativeView;
    private AlertDialog review;
    private boolean enrolling;
    private int generation;
    private LinearLayout list;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        computers = new Computers(this);
        accept(getIntent());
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
        if (Workspace.available(this)) {
            CheckBox option = new CheckBox(this);
            option.setText("Native Blood workspace (preview)");
            option.setChecked(nativeView);
            option.setOnCheckedChangeListener((button, checked) -> nativeView = checked);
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
            button(label, () -> unlock(host));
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
                deliver(turn, () -> {
                    review = new AlertDialog.Builder(this).setTitle("Pair with this computer?")
                            .setMessage(peer + "\n\nContinue only if you requested this pairing.")
                            .setPositiveButton("Pair", (d, i) -> enroll(request, code))
                            .setNegativeButton("Cancel", (d, i) -> home(""))
                            .setOnCancelListener(d -> home("")).show();
                });
            } catch (Exception error) {
                deliver(turn, () -> home("Invalid pairing link. Request a fresh link on your computer."));
            }
        });
    }

    private void enroll(byte[] request, String code) {
        screen("Confirm on your computer", "Check that the code matches before approving.");
        text(code, 32);
        enrolling = true;
        int turn = generation;
        worker.execute(() -> {
            byte[] issued = pair(request, true);
            deliver(turn, () -> {
                if (issued != null) save(issued);
                else {
                    enrolling = false;
                    home("Pairing failed. Check your network and request a new link.");
                }
            });
        });
    }

    private void save(byte[] issued) {
        screen("Saving computer…", "");
        int turn = generation;
        worker.execute(() -> {
            try {
                JSONObject entry = new JSONObject(new String(issued, UTF_8));
                boolean clean = computers.save(entry);
                deliver(turn, () -> {
                    enrolling = false;
                    if (clean) open(entry);
                    else home("Pairing saved. Checking old credentials…");
                });
            } catch (Exception error) {
                deliver(turn, () -> {
                    screen("Couldn’t save this pairing", "Unlock your phone and try again.");
                    button("Try saving again", () -> save(issued));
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
        if (page != null || workspace != null) home("");
        else super.onBackPressed();
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        if (request == Workspace.ATTACH && workspace != null) workspace.picked(result == RESULT_OK ? data : null);
        else super.onActivityResult(request, result, data);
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
