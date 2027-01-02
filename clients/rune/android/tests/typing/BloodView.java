package org.bloodlang.ui;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.List;
import static java.nio.charset.StandardCharsets.UTF_8;

/** Draws what is composed and hands on what is done, as view.c tells Blood to. */
public class BloodView extends android.view.View {
    /** What the shell got, and what stands in the box at the cursor. */
    public String shell, box;
    public List<String> boxes;
    public int backs, holds;
    public OnTouchListener touched;
    public boolean gone;
    public boolean darkIcons;
    /** As view.c reads them. */
    public List<String> looks;

    public BloodView(android.content.Context context) { super(context); }

    public void setDarkStatusBarIcons(boolean dark) { darkIcons = dark; }

    @Override public void setOnTouchListener(OnTouchListener to) { touched = to; }

    public void clear() { shell = box = ""; boxes = new ArrayList<>(); }

    public boolean postEvent(int code, byte[] data) {
        if (gone) return false;
        switch (code) {
            case 4: shell += new String(data, UTF_8); break;
            case 5: box = new String(data, UTF_8); boxes.add(box); break;
            case 6: shell += "<" + data[0] + ">"; break;
            case 7: backs++; break;
            case 8: shell += "[" + new String(data, UTF_8) + "]"; break;
            case 9:
                ByteBuffer look = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN);
                looks.add((look.getInt() == 1 ? "dark " : "light ") + look.getFloat());
                break;
            case 10: holds++; break;
            default: throw new AssertionError("event " + code);
        }
        return true;
    }
}
