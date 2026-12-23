package librepanel.app;

import android.annotation.TargetApi;
import android.view.WindowManager.LayoutParams;

/** What Android can from version 9 on. */
@TargetApi(28)
final class Since28 {
    private Since28() {}

    /** The panel has the whole screen, beside the camera's hole too. */
    static void fillCutout(LayoutParams window) {
        window.layoutInDisplayCutoutMode = LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
    }
}
