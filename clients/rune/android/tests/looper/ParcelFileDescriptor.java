package android.os;

import java.io.FileDescriptor;
import java.util.ArrayList;
import java.util.List;

/** Duplicates of one connection. A new one gets the lowest free number, as from the kernel. */
public final class ParcelFileDescriptor {
    private static final List<FileDescriptor> OPEN = new ArrayList<>();
    private final FileDescriptor file = new FileDescriptor();

    public static ParcelFileDescriptor fromFd(int fd) {
        ParcelFileDescriptor made = new ParcelFileDescriptor();
        int free = OPEN.indexOf(null);
        if (free < 0) OPEN.add(made.file);
        else OPEN.set(free, made.file);
        return made;
    }

    /** -1 once it is closed. */
    static int number(FileDescriptor file) { return OPEN.indexOf(file); }

    public FileDescriptor getFileDescriptor() { return file; }

    public void close() { OPEN.set(number(file), null); }
}
