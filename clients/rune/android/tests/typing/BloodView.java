package org.bloodlang.ui;

import java.util.ArrayList;
import java.util.List;
import static java.nio.charset.StandardCharsets.UTF_8;

/** Draws what is composed and hands on what is done, as view.c tells Blood to. */
public class BloodView extends android.view.View {
    /** What the shell got, and what stands in the box at the cursor. */
    public String shell, box;
    public List<String> boxes;

    public BloodView(android.content.Context context) { super(context); }

    public void clear() { shell = box = ""; boxes = new ArrayList<>(); }

    public boolean postEvent(int code, byte[] data) {
        switch (code) {
            case 4: shell += new String(data, UTF_8); break;
            case 5: box = new String(data, UTF_8); boxes.add(box); break;
            case 6: shell += "<" + data[0] + ">"; break;
            default: throw new AssertionError("event " + code);
        }
        return true;
    }
}
