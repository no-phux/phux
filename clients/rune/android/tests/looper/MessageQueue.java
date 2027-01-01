package android.os;

import java.io.FileDescriptor;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;

/** Keeps listeners as Android does over epoll, where only an open descriptor can be taken out. */
public final class MessageQueue {
    public interface OnFileDescriptorEventListener {
        int EVENT_INPUT = 1;
        int onFileDescriptorEvents(FileDescriptor file, int events);
    }

    private final Map<FileDescriptor, OnFileDescriptorEventListener> listeners = new HashMap<>();
    private final Set<Integer> epoll = new HashSet<>();

    public void addOnFileDescriptorEventListener(FileDescriptor file, int events, OnFileDescriptorEventListener heard) {
        // "Error adding epoll events for fd 143: File exists" is only logged.
        if (epoll.add(ParcelFileDescriptor.number(file))) listeners.put(file, heard);
    }

    public void removeOnFileDescriptorEventListener(FileDescriptor file) {
        if (listeners.remove(file) != null) epoll.remove(ParcelFileDescriptor.number(file));
    }

    /** The connection can be read. How many listeners heard it. */
    public int readable() {
        Map<FileDescriptor, OnFileDescriptorEventListener> now = new HashMap<>(listeners);
        now.forEach((file, heard) -> {
            int next = 0;
            // The listener ends with View.post, which is a stub in android.jar.
            try { next = heard.onFileDescriptorEvents(file, OnFileDescriptorEventListener.EVENT_INPUT); }
            catch (RuntimeException stub) { if (!"Stub!".equals(stub.getMessage())) throw stub; }
            if (next == 0) removeOnFileDescriptorEventListener(file);
        });
        return now.size();
    }
}
