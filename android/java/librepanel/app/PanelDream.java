package librepanel.app;

import android.service.dreams.DreamService;

/**
 * Android's screensaver: the panel by itself while the device charges, as its settings say. A touch
 * ends it, as with any other.
 */
public final class PanelDream extends DreamService implements PanelView.Around {
    private Screen screen;
    private PanelView panel;

    @Override
    public void onAttachedToWindow() {
        super.onAttachedToWindow();
        setInteractive(false);
        setFullscreen(true);
        setScreenBright(true); // (how light it is the PC says: Screen.light)
        screen = new Screen(getWindow());
        screen.fill(true);
        panel = new PanelView(this, this);
        setContentView(panel);
        if (new Keep(this).phone() == null) panel.instead(R.string.dream_unpaired);
        else if (!PanelView.canDraw(this)) panel.instead(R.string.too_old);
        else panel.showPc();
    }

    @Override
    public void onDreamingStarted() {
        super.onDreamingStarted();
        if (panel != null) panel.seen(true);
    }

    @Override
    public void onDreamingStopped() {
        if (panel != null) panel.seen(false);
        super.onDreamingStopped();
    }

    @Override
    public void onDetachedFromWindow() {
        if (panel != null) panel.close();
        panel = null;
        super.onDetachedFromWindow();
    }

    @Override
    public Screen screen() {
        return screen;
    }

    @Override
    public void left() {
        panel.instead(R.string.dream_unpaired);
    }
}
