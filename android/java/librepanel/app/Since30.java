package librepanel.app;

import android.annotation.TargetApi;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager.LayoutParams;

/** What Android can from version 11 on. */
@TargetApi(30)
final class Since30 {
    private Since30() {}

    static void fillCutout(LayoutParams window) {
        window.layoutInDisplayCutoutMode = LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
    }

    /**
     * The system's bars away or back, and the room they take; away, a swipe from the edge shows
     * them for a moment.
     *
     * <p>Up to Android 14 a window leaves the room of the bars free by itself, and with them gone
     * still that of the camera's hole: the panel then began below it. So it is told not to. From
     * Android 15 on no window of an app made for it does (and this does nothing).
     */
    @SuppressWarnings("deprecation") // (see above: Android 11 to 14 need it)
    static void bars(Window window, boolean shown) {
        window.setDecorFitsSystemWindows(shown);
        WindowInsetsController bars = window.getInsetsController();
        if (bars == null) return;
        int all = WindowInsets.Type.systemBars();
        if (shown) {
            bars.show(all);
        } else {
            bars.setSystemBarsBehavior(
                    WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
            bars.hide(all);
        }
    }
}
