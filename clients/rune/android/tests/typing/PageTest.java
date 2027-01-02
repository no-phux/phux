package dev.phux.phone;

import android.view.KeyEvent;
import android.view.inputmethod.InputConnection;
import android.webkit.WebView;

import java.lang.reflect.Field;
import java.lang.reflect.Proxy;
import java.util.function.Consumer;

/** Gboard kept some of the Escapes that it saw before the page. It gets one only to end what it composes.
 *  And it wrote ㅊ for Control-C: a letter with Control or Alt goes to the page, which ends what is composed. */
public final class PageTest {
    private static WebView page;
    private static KeyEvent press;

    public static void main(String[] args) throws Exception {
        Field raw = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        raw.setAccessible(true);
        sun.misc.Unsafe unsafe = (sun.misc.Unsafe) raw.get(null);
        page = (WebView) unsafe.allocateInstance(Class.forName("dev.phux.phone.ShareActivity$Page"));
        press = new KeyEvent();

        takes("with no field");
        page.field = (InputConnection) Proxy.newProxyInstance(PageTest.class.getClassLoader(),
                new Class<?>[] {InputConnection.class}, (self, method, with) -> { throw new AssertionError(method); });
        InputConnection typing = page.onCreateInputConnection(null);
        takes("before a word");
        for (int code : new int[] {KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_BACK})
            assert !page.onKeyPreIme(code, press) && page.keys == 0 : "key " + code + " passes the keyboard app by";

        ends(typing, t -> t.setComposingText("ㅎ", 1), t -> t.commitText("하", 1));
        ends(typing, t -> t.setComposingText("ㅎ", 1, null), t -> t.commitText("하", 1, null));
        ends(typing, t -> t.setComposingRegion(1, 2), t -> t.finishComposingText());
        ends(typing, t -> t.setComposingRegion(1, 2, null), t -> t.setComposingText("", 1));
        ends(typing, t -> t.setComposingText("ㅎ", 1), t -> page.onCreateInputConnection(null));
        chords(typing);
        System.out.println("The page gets each Escape once, and the keyboard app one that ends what it composes");
    }

    private static void chords(InputConnection typing) {
        for (boolean composing : new boolean[] {false, true}) {
            if (composing) typing.setComposingText("한", 1);
            for (int code : new int[] {KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_C, KeyEvent.KEYCODE_Z}) {
                press.ctrl = true;
                chord(code, "Control");
                press.ctrl = false;
                press.alt = true;
                chord(code, "Alt");
                press.alt = false;
                assert !page.onKeyPreIme(code, press) && page.keys == 0 : "letter " + code + " passes the keyboard app by";
            }
            // Its own keys stay its own, whatever is held: what changes the language is no letter.
            press.ctrl = true;
            for (int code : new int[] {KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_BACK})
                assert !page.onKeyPreIme(code, press) && page.keys == 0 : "Control with key " + code + " passes the keyboard app by";
            press.ctrl = false;
        }
        System.out.println("A letter pressed with Control or Alt goes to the page and not to the keyboard app");
    }

    /** The keyboard app sees the letter come up: for an Alt that it saw alone it opens its emoji. */
    private static void chord(int code, String held) {
        assert page.onKeyPreIme(code, press) && page.keys == 1 : held + " with letter " + code + " goes to the keyboard app";
        page.keys = 0;
        press.action = KeyEvent.ACTION_UP;
        assert !page.onKeyPreIme(code, press) && page.keys == 0 : "the keyboard app does not see letter " + code + " come up";
        press.action = KeyEvent.ACTION_DOWN;
    }

    private static void ends(InputConnection typing, Consumer<InputConnection> compose, Consumer<InputConnection> end) {
        compose.accept(typing);
        assert !page.onKeyPreIme(KeyEvent.KEYCODE_ESCAPE, press) && page.keys == 0 : "Escape cannot end what is composed";
        end.accept(typing);
        takes("after a word");
    }

    private static void takes(String when) {
        assert page.onKeyPreIme(KeyEvent.KEYCODE_ESCAPE, press) : "Escape goes to the keyboard app " + when;
        assert page.keys == 1 : "the page got Escape " + page.keys + " times " + when;
        page.keys = 0;
    }
}
