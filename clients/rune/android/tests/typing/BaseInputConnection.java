package android.view.inputmethod;

/** The platform's, whose constructor throws outside of Android. The editor overrides all that it uses. */
public abstract class BaseInputConnection implements InputConnection {
    public BaseInputConnection(android.view.View view, boolean full) { }
}
