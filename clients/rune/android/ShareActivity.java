package dev.phux.phone;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.res.AssetManager;
import android.net.Uri;
import android.os.Bundle;
import android.os.Message;
import android.view.KeyEvent;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputConnectionWrapper;
import android.view.inputmethod.TextAttribute;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.Collections;
import java.util.concurrent.atomic.AtomicReference;

/** A shared session lives only as long as this activity. No bridge to paired computers. */
public final class ShareActivity extends Activity {
    private static final String ORIGIN = "https://appassets.androidplatform.net/";
    private WebView page;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        Intent intent = getIntent();
        String link = null;
        if (Intent.ACTION_SEND.equals(intent.getAction())) {
            link = intent.getStringExtra(Intent.EXTRA_TEXT);
        } else if (Intent.ACTION_VIEW.equals(intent.getAction())) {
            link = intent.getDataString();
        }
        setIntent(new Intent());
        if (link == null || link.length() > 16384) link = "";

        page = local(this, new LocalPage(getAssets(), link.trim()));
        setContentView(framed(this, page));
        page.loadUrl(ORIGIN + "index.html");
    }

    static WebView local(Activity activity, LocalPage client) {
        activity.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        WebView page = new Page(activity);
        page.setSaveEnabled(false);
        page.setImportantForAutofill(WebView.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        WebSettings settings = page.getSettings();
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setCacheMode(WebSettings.LOAD_NO_CACHE);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        // A link the person agreed to open goes to their browser, and never
        // replaces this page.
        settings.setSupportMultipleWindows(true);
        page.setWebChromeClient(new Links(activity));
        settings.setJavaScriptEnabled(true);
        page.setWebViewClient(client);
        return page;
    }

    /** The page of both activities, which loses no Escape and no chord to the keyboard app. */
    static final class Page extends WebView {
        /** Whether the keyboard app has not settled its text yet. It says so on a thread of WebView's. */
        private volatile boolean composing;

        Page(Activity activity) { super(activity); }

        /** Gboard sees a key first, and keeps an Escape now and then. It is the keyboard's only while that composes.
         *  For a letter it writes the one of its layout, whatever Control or Alt say: the page ends what is composed. */
        @Override public boolean onKeyPreIme(int code, KeyEvent event) {
            boolean ours = code == KeyEvent.KEYCODE_ESCAPE && !composing;
            // It still sees the letter come up: for an Alt with no key between it opens its emoji.
            if (code >= KeyEvent.KEYCODE_A && code <= KeyEvent.KEYCODE_Z)
                ours = (event.isCtrlPressed() || event.isAltPressed()) && event.getAction() == KeyEvent.ACTION_DOWN;
            return ours ? dispatchKeyEvent(event) : super.onKeyPreIme(code, event);
        }

        @Override public InputConnection onCreateInputConnection(EditorInfo info) {
            composing = false;
            InputConnection field = super.onCreateInputConnection(info);
            return field == null ? null : new InputConnectionWrapper(field, false) {
                @Override public boolean setComposingText(CharSequence text, int cursor) {
                    composing = text.length() > 0;
                    return super.setComposingText(text, cursor);
                }
                @Override public boolean setComposingText(CharSequence text, int cursor, TextAttribute about) {
                    composing = text.length() > 0;
                    return super.setComposingText(text, cursor, about);
                }
                @Override public boolean setComposingRegion(int start, int end) {
                    composing = start != end;
                    return super.setComposingRegion(start, end);
                }
                @Override public boolean setComposingRegion(int start, int end, TextAttribute about) {
                    composing = start != end;
                    return super.setComposingRegion(start, end, about);
                }
                @Override public boolean commitText(CharSequence text, int cursor) {
                    composing = false;
                    return super.commitText(text, cursor);
                }
                @Override public boolean commitText(CharSequence text, int cursor, TextAttribute about) {
                    composing = false;
                    return super.commitText(text, cursor, about);
                }
                @Override public boolean finishComposingText() {
                    composing = false;
                    return super.finishComposingText();
                }
            };
        }
    }

    /** Keeps the page clear of the system bars and the keyboard: a WebView does not do so itself. */
    static FrameLayout framed(Activity activity, WebView page) {
        FrameLayout frame = new FrameLayout(activity);
        frame.setFitsSystemWindows(true);
        frame.setBackgroundColor(0xff111111); // --paper in phux.css
        frame.addView(page);
        return frame;
    }

    static boolean isWeb(String url) {
        return url.startsWith("https://") || url.startsWith("http://");
    }

    private static final class Links extends WebChromeClient {
        private final Activity activity;

        Links(Activity activity) { this.activity = activity; }

        @Override public boolean onCreateWindow(WebView page, boolean dialog, boolean tapped, Message result) {
            if (!tapped) return false;
            // Android names the address only to the new window, which never loads it.
            WebView window = new WebView(activity);
            window.setWebViewClient(new WebViewClient() {
                @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                    if (isWeb(request.getUrl().toString())) {
                        try {
                            activity.startActivity(new Intent(Intent.ACTION_VIEW, request.getUrl())
                                    .addCategory(Intent.CATEGORY_BROWSABLE));
                        } catch (ActivityNotFoundException ignored) { }
                    }
                    view.post(view::destroy);
                    return true;
                }
            });
            ((WebView.WebViewTransport) result.obj).setWebView(window);
            result.sendToTarget();
            return true;
        }
    }

    @Override protected void onDestroy() {
        if (page != null) {
            if (page.getParent() instanceof ViewGroup) ((ViewGroup) page.getParent()).removeView(page);
            page.destroy();
        }
        super.onDestroy();
    }

    static class LocalPage extends WebViewClient {
        static final String PAIRED = "https://paired.invalid/";
        private final AssetManager assets;
        private final AtomicReference<String> invite;

        LocalPage(AssetManager assets, String link) {
            this.assets = assets;
            invite = link == null ? null : new AtomicReference<>(link);
        }

        @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
            // In particular, a program in a terminal cannot navigate this view.
            return true;
        }

        @Override public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
            Uri uri = request.getUrl();
            // WebView may fetch on several threads. Hand the invite off exactly once,
            // without putting it in a URL, script, cache, or JavaScript interface.
            if (invite != null && (ORIGIN + "invite").equals(uri.toString())) {
                byte[] bytes = invite.getAndSet("").getBytes(StandardCharsets.UTF_8);
                return new WebResourceResponse("text/plain", "UTF-8", 200, "OK",
                        Collections.singletonMap("Cache-Control", "no-store"), new ByteArrayInputStream(bytes));
            }
            String name = uri.getLastPathSegment();
            String type = mime(name);
            String origin = invite == null ? PAIRED : ORIGIN;
            if (type != null && (origin + name).equals(uri.toString())) {
                try {
                    return new WebResourceResponse(type, null, assets.open("phone/" + name));
                } catch (IOException ignored) {
                    // A missing local file must never fall through to the network.
                }
            }
            return new WebResourceResponse("text/plain", "UTF-8", 404, "Not found", null,
                    new ByteArrayInputStream(new byte[0]));
        }

        private String mime(String name) {
            if (name == null) return null;
            if (invite == null) {
                if (name.equals("paired.html")) return "text/html";
                if (name.equals("paired.js")) return "text/javascript";
                if (name.endsWith(".html") || name.endsWith(".js")) return null;
            }
            switch (name) {
                case "index.html": return "text/html";
                case "phone.js":
                case "phux.js": return "text/javascript";
                case "phux.css": return "text/css";
                case "phux.wasm": return "application/wasm";
                case "PaperMono-Regular.woff2": return "font/woff2";
                case "Icons.ttf": return "font/ttf";
                default: return null;
            }
        }
    }
}
