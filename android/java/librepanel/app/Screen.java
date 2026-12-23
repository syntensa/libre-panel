package librepanel.app;

import android.os.Build;
import android.provider.Settings;
import android.view.View;
import android.view.Window;
import android.view.WindowManager.LayoutParams;

import librepanel.core.Light;

/** The device's screen, where the panel is on it: whole, on, and as light as the PC says. */
final class Screen {
    private final Window window;

    Screen(Window window) {
        this.window = window;
    }

    @SuppressWarnings("deprecation") // (the flags are the way before Android 11)
    void fill(boolean whole) {
        if (Build.VERSION.SDK_INT >= 30) {
            Since30.bars(window, !whole);
        } else {
            int flags =
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                            | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                            | View.SYSTEM_UI_FLAG_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                            | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY;
            window.getDecorView().setSystemUiVisibility(whole ? flags : 0);
        }
        LayoutParams now = window.getAttributes();
        if (Build.VERSION.SDK_INT >= 30) Since30.fillCutout(now);
        else if (Build.VERSION.SDK_INT >= 28) Since28.fillCutout(now);
        set(now);
    }

    /**
     * What is changed about the window, told to Android. An activity passes it on by itself; the
     * screensaver's window does not (DreamService.onWindowAttributesChanged does nothing).
     */
    private void set(LayoutParams now) {
        window.setAttributes(now);
        View whole = window.getDecorView();
        if (whole.isAttachedToWindow()) window.getWindowManager().updateViewLayout(whole, now);
    }

    void keepOn(boolean on) {
        LayoutParams now = window.getAttributes();
        if (on) now.flags |= LayoutParams.FLAG_KEEP_SCREEN_ON;
        else now.flags &= ~LayoutParams.FLAG_KEEP_SCREEN_ON;
        set(now);
    }

    /** 0 to 100, of the light the person set; 100: just that. */
    void light(int level) {
        LayoutParams now = window.getAttributes();
        int own =
                Settings.System.getInt(
                        window.getContext().getContentResolver(),
                        Settings.System.SCREEN_BRIGHTNESS,
                        128);
        float light = Light.window(level, own);
        if (now.screenBrightness == light) return;
        now.screenBrightness = light;
        set(now);
    }
}
