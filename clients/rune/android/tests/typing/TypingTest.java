package dev.phux.phone;

import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

import org.bloodlang.ui.BloodView;

import java.lang.reflect.Field;
import java.util.Arrays;

/** The shell gets each composed word once, and the word leaves the box at the cursor when it does. */
public final class TypingTest {
    private static sun.misc.Unsafe unsafe;
    private static BloodView seen;
    private static Object editor;

    public static void main(String[] args) throws Exception {
        Field raw = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        raw.setAccessible(true);
        unsafe = (sun.misc.Unsafe) raw.get(null);
        seen = (BloodView) unsafe.allocateInstance(BloodView.class);
        Object workspace = unsafe.allocateInstance(Workspace.class);
        set(workspace, "surface", seen);
        editor = unsafe.allocateInstance(Class.forName("dev.phux.phone.Workspace$Editor"));
        set(editor, "this$0", workspace);
        set(editor, "composing", "");

        InputConnection typing = open();
        compose(typing, "ㅎ", "하", "한");
        assert seen.box.equals("한") && seen.shell.isEmpty();
        typing.commitText("한", 1);
        typing.commitText(" ", 1);
        check("한 ");

        typing = open();
        compose(typing, "한");
        typing.finishComposingText();
        typing.finishComposingText();
        check("한");

        // Enter from the keyboard, after the word and in place of it.
        typing = open();
        compose(typing, "한");
        typing.finishComposingText();
        typing.commitText("\n", 1);
        check("한<13>");
        typing = open();
        compose(typing, "한");
        typing.commitText("\n", 1);
        check("<13>");

        // The final consonant of 글 goes on to the next syllable.
        typing = open();
        compose(typing, "한");
        typing.commitText("한", 1);
        compose(typing, "그", "글");
        typing.commitText("그", 1);
        compose(typing, "리");
        assert seen.box.equals("리") && seen.shell.equals("한그");
        typing.finishComposingText();
        check("한그리");

        // Another keyboard takes over, and its letters stand in no box.
        typing = open();
        compose(typing, "한");
        connect().commitText("a", 1);
        check("a");

        // The app took the composed letter as the key of a chord: it is typed no more, also not when the keyboard app ends it.
        typing = open();
        compose(typing, "ㅊ");
        end(false);
        check("");
        typing.finishComposingText();
        check("");

        typing = open();
        typing.commitText("a", 1);
        assert seen.boxes.isEmpty() : "a letter that was never composed emptied the box";
        // Gboard gives a clip of several lines in one piece. An Enter stays one, also with the word before it.
        for (String[] one : new String[][] {{"echo ONE\necho TWO", "[echo ONE\necho TWO]"}, {"a\r\nb\r\n", "[a\r\nb\r\n]"},
                {"a\n\n", "[a\n\n]"}, {"\nb", "[\nb]"}, {"\n", "<13>"}, {"word\n", "word\n"}, {"word\r\n", "word\r\n"}, {"\n\n", "\n\n"}}) {
            typing = open();
            typing.commitText(one[0], 1);
            check(one[1]);
        }
        // What was composed is no clip, whatever is in it.
        typing = open();
        compose(typing, "one\ntwo");
        typing.finishComposingText();
        check("one\ntwo");
        typing = open();
        compose(typing, "one");
        typing.commitText("one\ntwo", 1);
        check("one\ntwo");
        // A chord or a finger ends what is composed: it is typed then, and not again when the keyboard app ends it.
        typing = open();
        compose(typing, "하", "한");
        end(true);
        check("한");
        typing.finishComposingText();
        end(true);
        check("한");
        System.out.println("A composed word goes to the shell once and leaves the cursor");
        copyMode();
    }

    /** Of the keys with Space only Control-Shift-Space is the app's, and only where it is a command's. The keyboard
     *  app changes its language by it and by Control-Space, and sees it come up. */
    private static void copyMode() {
        android.view.KeyEvent press = new android.view.KeyEvent();
        int space = android.view.KeyEvent.KEYCODE_SPACE;
        for (int held = 0; held < 8; held++) {
            press.ctrl = (held & 1) != 0;
            press.shift = (held & 2) != 0;
            press.alt = (held & 4) != 0;
            assert ChordKey.first(space, press, true, true) == (held == 3) : "Space with " + held + " held, a command on Control-Shift-Space";
            assert !ChordKey.first(space, press, true, false) : "Space with " + held + " held, and no command on it";
        }
        press.ctrl = press.shift = true;
        press.alt = false;
        press.action = android.view.KeyEvent.ACTION_UP;
        assert !ChordKey.first(space, press, true, true) : "the keyboard app does not see Space come up";
        System.out.println("Control-Shift-Space is the app's where it is a command's, and no other key with Space");
    }

    private static void end(boolean typed) throws Exception {
        java.lang.reflect.Method done = editor.getClass().getDeclaredMethod("end", boolean.class);
        done.setAccessible(true);
        try { done.invoke(editor, typed); }
        // It ends where it tells the keyboard app to begin anew, which android.jar cannot.
        catch (java.lang.reflect.InvocationTargetException stub) { assert "Stub!".equals(stub.getCause().getMessage()) : stub.getCause(); }
    }

    private static InputConnection open() throws Exception {
        InputConnection typing = connect();
        seen.clear();
        return typing;
    }

    private static InputConnection connect() throws Exception {
        EditorInfo info = (EditorInfo) unsafe.allocateInstance(EditorInfo.class);
        return ((android.view.View) editor).onCreateInputConnection(info);
    }

    private static void compose(InputConnection typing, String... steps) {
        Arrays.stream(steps).forEach(step -> typing.setComposingText(step, 1));
    }

    private static void check(String shell) {
        assert seen.shell.equals(shell) : "the shell got " + seen.shell + " and not " + shell;
        assert seen.box.isEmpty() : seen.box + " is still drawn after the shell got " + shell;
    }

    private static void set(Object of, String name, Object value) throws Exception {
        Field field = of.getClass().getDeclaredField(name);
        unsafe.putObject(of, unsafe.objectFieldOffset(field), value);
    }
}
