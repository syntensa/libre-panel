package librepanel.app;

import android.annotation.TargetApi;
import android.app.Activity;
import android.window.OnBackInvokedDispatcher;

/** What Android can from version 13 on. */
@TargetApi(33)
final class Since33 {
    private Since33() {}

    /** "Back", as Android 16 asks for it: it calls onBackPressed no longer. */
    static void onBack(Activity activity, Runnable back) {
        activity.getOnBackInvokedDispatcher()
                .registerOnBackInvokedCallback(
                        OnBackInvokedDispatcher.PRIORITY_DEFAULT, back::run);
    }
}
