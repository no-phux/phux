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
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.json.JSONArray;
import org.json.JSONObject;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

import static java.nio.charset.StandardCharsets.UTF_8;

public final class PhoneActivity extends Activity {
    static { System.loadLibrary("phux_rune_android"); }
    private static native byte[] pair(byte[] input, boolean confirmed);
    static native int dial(byte[] identity);

    private static final ExecutorService worker = Executors.newSingleThreadExecutor();
    private Computers computers;
    private Session session;
    private WebView page;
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
                JSONArray saved = computers.load();
                deliver(turn, () -> show(saved));
            } catch (Exception error) {
                deliver(turn, () -> {
                    text("Couldn’t unlock saved computers. Unlock this phone and try again.", 17);
                    button("Try again", () -> home(""));
                });
            }
        });
    }

    private void show(JSONArray saved) {
        for (int i = 0; i < saved.length(); i++) {
            JSONObject entry = saved.optJSONObject(i);
            JSONObject host = entry.optJSONObject("configuration");
            String endpoint = host.optString("endpoint");
            String label = host.isNull("name") ? endpoint : host.optString("name") + "\n" + endpoint;
            button(label, () -> open(entry));
        }
        text("Run phux pair --enroll on your computer, then open or paste the link here.", 17);
        button("Paste pairing link", () -> {
            ClipData clip = getSystemService(ClipboardManager.class).getPrimaryClip();
            CharSequence value = clip == null || clip.getItemCount() == 0 ? null : clip.getItemAt(0).getText();
            review(value == null ? "" : value.toString().trim());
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
                String endpoint = entry.getJSONObject("configuration").getString("endpoint");
                JSONArray old = computers.load();
                JSONArray next = new JSONArray().put(entry);
                for (int i = 0; i < old.length(); i++) {
                    JSONObject item = old.getJSONObject(i);
                    if (!endpoint.equals(item.getJSONObject("configuration").getString("endpoint")))
                        next.put(item);
                }
                computers.save(next);
                deliver(turn, () -> { enrolling = false; open(entry); });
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
        session = new Session(this, entry.toString().getBytes(UTF_8));
        page = ShareActivity.local(this, session);
        // LocalPage returns a local 404 for every other request. The paired
        // page's CSP also forbids remote connections, including WebSockets.
        setContentView(page);
        page.loadUrl(Session.PAIRED + "paired.html");
    }

    private void closePage() {
        if (session == null) return;
        session.end();
        if (page.getParent() instanceof ViewGroup) ((ViewGroup) page.getParent()).removeView(page);
        page.destroy();
        page = null;
        session = null;
    }

    @Override public void onBackPressed() {
        if (page != null) home("");
        else super.onBackPressed();
    }

    @Override protected void onDestroy() {
        generation++;
        closePage();
        if (review != null) review.dismiss();
        super.onDestroy();
    }
}
