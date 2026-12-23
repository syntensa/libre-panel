package librepanel.core;

/** The PC's brightness for the panel (0 to 100), as the phone's own light. */
public final class Light {
    /** The light is the phone's own business: as bright as its settings say. */
    public static final float OWN = -1f; // (WindowManager's BRIGHTNESS_OVERRIDE_NONE)

    private Light() {}

    /**
     * The window's light, 0 to 1: at 100 the phone's own, below that so much of it, so that a panel
     * dimmed for the night is never brighter than before. {@code own}: the light set in the phone's
     * settings, 0 to 255.
     */
    public static float window(int level, int own) {
        if (level >= 100) return OWN;
        float light = Math.max(1, Math.min(255, own)) / 255f;
        return Math.max(0.004f, light * Math.max(0, level) / 100f);
    }
}
