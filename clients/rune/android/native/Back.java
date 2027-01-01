package dev.phux.phone;

/** Whether the renderer still takes each Back. One that takes nothing must not keep the person in. */
final class Back {
    /** When the first one was sent that it has not taken, or 0. */
    private volatile long since;

    boolean waits() {
        long now = System.nanoTime();
        if (since == 0) since = now;
        return now - since < 1_000_000_000L;
    }

    /** On the render thread. */
    void taken() { since = 0; }
}
