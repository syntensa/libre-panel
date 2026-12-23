package librepanel.app;

import android.annotation.SuppressLint;
import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.webkit.JavascriptInterface;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebStorage;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.TextView;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.InetSocketAddress;
import java.util.Arrays;
import java.util.Collections;
import java.util.LinkedHashSet;
import java.util.Locale;
import java.util.Set;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

import librepanel.core.Address;
import librepanel.core.Course;
import librepanel.core.Finder;
import librepanel.core.Pc;
import librepanel.core.Relay;

/**
 * The panel: the page the PC serves (data/phone), in the part of Android that shows web pages. The
 * app and the screensaver both have one. It draws nothing itself; it finds the PC, opens the page
 * through the {@link Relay}, and until the PC answers says so and tries again.
 */
final class PanelView extends FrameLayout {
    /** Whose window it is in. */
    interface Around {
        Screen screen();

        /** The PC no longer knows this device. */
        void left();
    }

    /**
     * The oldest Chromium the page runs in: its program (WebAssembly) is built with reference
     * types, which came with 96. The last WebView for Android 6 is 106, the last for Android 5
     * is 95: hence minSdkVersion 23 in the manifest.
     */
    private static final int OLDEST = 96;

    /** After so long without the PC the screen is as dark as it gets. */
    private static final long DARK_AFTER = 600000;

    private final Around around;
    private final Keep keep;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final TextView note;
    private final Course course = new Course();

    private WebView web;
    private Relay relay;
    private boolean over = false;
    /** what the relay asks for: the PC's address now */
    private volatile InetSocketAddress pc;
    /** what it is to show: null (nothing), "pc" or "demo" */
    private String shows;
    /** counts up: a thread that works for an older one stops */
    private volatile int turn = 0;
    private volatile boolean looking = false;
    private boolean seen = false;
    /** how light the PC wants it; it is as dark as it gets while that is long gone */
    private int light = 100;

    private volatile boolean dark = false;

    PanelView(Context context, Around around) {
        super(context);
        this.around = around;
        keep = new Keep(context);
        setBackgroundColor(context.getColor(R.color.ground));
        note = new TextView(context);
        note.setTextColor(context.getColor(R.color.muted));
        note.setTextSize(16);
        note.setGravity(Gravity.CENTER);
        int room = Math.round(24 * getResources().getDisplayMetrics().density);
        note.setPadding(room, room, room, room);
        note.setVisibility(GONE);
        addView(
                note,
                new LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        Gravity.BOTTOM));
    }

    /** Whether the page can run here; see {@link #OLDEST}. */
    static boolean canDraw(Context context) {
        try {
            String agent = WebSettings.getDefaultUserAgent(context);
            Matcher version = Pattern.compile("Chrome/(\\d+)").matcher(agent);
            return version.find() && Integer.parseInt(version.group(1)) >= OLDEST;
        } catch (RuntimeException error) {
            return false; // (there is none, or it is being updated this moment)
        }
    }

    // -- what it is told ---------------------------------------------------------------------

    /** The panel of the PC this device is connected with, as soon as that answers. */
    void showPc() {
        begin("pc");
        around.screen().keepOn(true);
    }

    /** The demonstration: Libre Panel's own renderer with made-up readings, all from the app. */
    void showDemo() {
        begin("demo");
        around.screen().keepOn(true);
    }

    boolean showsDemo() {
        return "demo".equals(shows);
    }

    private void begin(String what) {
        dropWeb();
        say(null);
        shows = what;
        light = 100;
        seek();
    }

    /** It is seen from now on, or no longer: then nothing is asked for and nothing is drawn. */
    void seen(boolean now) {
        if (seen == now) return;
        seen = now;
        if (web != null) {
            if (now) web.onResume();
            else web.onPause();
        } else if (now) {
            seek();
        } else {
            turn++;
        }
    }

    /** The end of it: everything it opened is closed. */
    void close() {
        turn++;
        shows = null;
        seen = false;
        dropWeb();
        main.removeCallbacksAndMessages(null);
        shut(true);
    }

    // -- finding the PC -------------------------------------------------------------------------

    /** Opens the page once there is somebody to give it; asks again until then. */
    private void seek() {
        int mine = ++turn;
        String what = shows;
        if (what == null || !seen || web != null) return;
        Thread thread =
                new Thread(
                        () -> {
                            Relay open = open();
                            if (open == null) return;
                            if (what.equals("demo") || find(mine)) {
                                main.post(() -> load(mine, open));
                            }
                        },
                        "seek");
        thread.start();
    }

    /** The relay, opened once. (Not on the thread that draws: Android lets that open nothing.) */
    private synchronized Relay open() {
        if (relay != null || over) return relay;
        try {
            relay = new Relay(new Side(), keep.word(), keep.port());
            if (keep.port() == 0) keep.port(relay.port());
        } catch (IOException error) {
            main.post(() -> say(error.getLocalizedMessage()));
        }
        return relay;
    }

    private synchronized void shut(boolean forGood) {
        over |= forGood;
        if (relay != null) relay.close();
        relay = null;
    }

    /** Waits until the PC answers; false where nobody waits for that any more. */
    private boolean find(int mine) {
        boolean removed = false;
        while (mine == turn) {
            Pc.Known phone = keep.phone();
            if (phone == null) return false;
            Pc.Here here = ask(phone);
            if (here == Pc.Here.YES) {
                course.answered();
                return mine == turn;
            }
            long now = SystemClock.elapsedRealtime();
            long pause = course.missed(now);
            boolean searches = course.searches(now);
            // (it does not know this device, or another has its address by now: look for it at
            // once, and only where it is nowhere else either is this device no longer connected)
            boolean search = searches || (here == Pc.Here.REMOVED && !removed);
            removed |= here == Pc.Here.REMOVED;
            if (search && look(phone)) return mine == turn;
            if (here == Pc.Here.REMOVED) {
                main.post(
                        () -> {
                            if (mine == turn) leave();
                        });
                return false;
            }
            main.post(
                    () -> {
                        if (mine != turn) return;
                        say(getContext().getString(R.string.trying));
                        if (course.gone(SystemClock.elapsedRealtime()) > DARK_AFTER) dark(true);
                    });
            SystemClock.sleep(pause);
        }
        return false;
    }

    /** Asks at the address it had, then at the one its name leads to now. */
    private Pc.Here ask(Pc.Known phone) {
        Pc.Here said = null;
        Set<String> addresses = new LinkedHashSet<>(Arrays.asList(keep.last(), keep.typed()));
        for (String each : addresses) {
            try {
                InetSocketAddress to = Address.read(each).find();
                Pc.Here here = Pc.here(to, phone);
                if (here == Pc.Here.YES) {
                    found(to);
                    return here;
                }
                if (said != Pc.Here.REMOVED) said = here;
            } catch (IOException | Address.Wrong error) {
                // (nobody there)
            }
        }
        return said;
    }

    /** Looks for it all over the home network. */
    private boolean look(Pc.Known phone) {
        int port = Address.PORT;
        try {
            port = Address.read(keep.typed()).port;
        } catch (Address.Wrong error) {
            // (the usual one)
        }
        InetSocketAddress to = Finder.find(phone, port, Finder.around());
        if (to == null) return false;
        course.answered();
        found(to);
        return true;
    }

    private void found(InetSocketAddress to) {
        pc = to;
        keep.moved(Address.said(to));
    }

    /** The page was there and the PC is gone: the page tries again by itself; here it is looked
     * for elsewhere, once that is worth it. */
    private void missed() {
        long now = SystemClock.elapsedRealtime();
        course.missed(now);
        if (!dark && course.gone(now) > DARK_AFTER) main.post(() -> dark(true));
        Pc.Known phone = keep.phone();
        if (looking || phone == null || !course.searches(now)) return;
        looking = true;
        Thread thread =
                new Thread(
                        () -> {
                            boolean found = look(phone);
                            looking = false;
                            if (found) main.post(this::wake);
                        },
                        "look");
        thread.start();
    }

    private void dark(boolean now) {
        dark = now;
        around.screen().light(now ? 0 : light);
    }

    /** The page is told that a try is worth it now (phone.js listens for this one). */
    private void wake() {
        if (web != null) web.evaluateJavascript("dispatchEvent(new Event('online'))", null);
    }

    // -- the page ---------------------------------------------------------------------------------

    private void load(int mine, Relay from) {
        if (mine != turn || shows == null || web != null) return;
        say(null);
        dark(false);
        web = page(from);
        addView(web, 0);
        if (showsDemo()) {
            String language = Locale.getDefault().getLanguage();
            web.loadUrl(from.address() + "own/demo/index.html?language=" + language);
            return;
        }
        Pc.Known phone = keep.phone();
        if (phone == null) return;
        web.addJavascriptInterface(new Bridge(), "LibrePanelApp");
        // (what follows the # goes to nobody, and the page takes it out of its address)
        web.loadUrl(from.address() + "pc/#t=" + phone.token);
    }

    @SuppressLint("SetJavaScriptEnabled")
    private WebView page(Relay from) {
        WebView made = new WebView(getContext());
        int flags = getContext().getApplicationInfo().flags;
        WebView.setWebContentsDebuggingEnabled((flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0);
        made.setBackgroundColor(getContext().getColor(R.color.ground));
        made.setOverScrollMode(View.OVER_SCROLL_NEVER);
        made.setVerticalScrollBarEnabled(false);
        made.setHorizontalScrollBarEnabled(false);
        made.setLongClickable(false);
        made.setOnLongClickListener(view -> true);
        made.setHapticFeedbackEnabled(false);
        WebSettings settings = made.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true); // (the page loads itself anew after an update)
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setGeolocationEnabled(false);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        settings.setMediaPlaybackRequiresUserGesture(false);
        settings.setSupportZoom(false);
        made.setWebViewClient(new Client(from.address()));
        return made;
    }

    private void dropWeb() {
        if (web == null) return;
        WebView old = web;
        web = null;
        removeView(old);
        old.stopLoading();
        old.destroy();
    }

    /** The page did not come, or its process ended: from the start, after a moment. */
    private void failed(WebView which) {
        if (web == null || web != which) return;
        dropWeb();
        int mine = ++turn;
        main.postDelayed(
                () -> {
                    if (mine == turn) seek();
                },
                2000);
    }

    /** No longer connected: what was kept for that PC goes. */
    private void leave() {
        turn++;
        shows = null;
        dropWeb();
        say(null);
        keep.forget();
        pc = null;
        shut(false);
        WebStorage.getInstance().deleteAllData();
        around.screen().keepOn(false);
        light = 100;
        dark(false);
        around.left();
    }

    private void say(String text) {
        note.setText(text == null ? "" : text);
        note.setVisibility(text == null ? GONE : VISIBLE);
    }

    /** A line of text in the panel's place, for the screensaver. */
    void instead(int text) {
        say(getContext().getString(text));
    }

    /** What the relay asks of the app. */
    private final class Side implements Relay.App {
        @Override
        public InetSocketAddress pc() {
            return pc;
        }

        @Override
        public void answered() {
            course.answered();
            if (dark) main.post(() -> dark(false));
        }

        @Override
        public void missed() {
            PanelView.this.missed();
        }

        @Override
        public InputStream own(String name) {
            try {
                return getContext().getAssets().open(name);
            } catch (IOException error) {
                return null;
            }
        }
    }

    /**
     * What the page may ask of the app (data/phone/phone.js, `app`), and all of it. It is there for
     * the PC's page alone, not for the demonstration, and no other page is ever opened.
     */
    private final class Bridge {
        @JavascriptInterface
        public void keepOn(boolean on) {
            page(() -> around.screen().keepOn(on));
        }

        @JavascriptInterface
        public void brightness(int level) {
            page(
                    () -> {
                        light = Math.max(0, Math.min(100, level));
                        dark(false);
                    });
        }

        @JavascriptInterface
        public void leave() {
            page(PanelView.this::leave);
        }

        private void page(Runnable work) {
            main.post(
                    () -> {
                        if (web != null && "pc".equals(shows)) work.run();
                    });
        }
    }

    /** The page's way out into the world: there is none but the relay. */
    private final class Client extends WebViewClient {
        private final String own;

        Client(String own) {
            this.own = own;
        }

        @Override
        public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest asked) {
            if (asked.getUrl().toString().startsWith(own)) return null; // (as it goes)
            return new WebResourceResponse(
                    "text/plain",
                    null,
                    403,
                    "Forbidden",
                    Collections.emptyMap(),
                    new ByteArrayInputStream(new byte[0]));
        }

        @Override
        @SuppressWarnings("deprecation") // (the only one of the two Android 6 calls)
        public boolean shouldOverrideUrlLoading(WebView view, String url) {
            return !url.startsWith(own);
        }

        @Override
        public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest asked) {
            Uri url = asked.getUrl();
            if (url.toString().startsWith(own)) return false;
            // (a link that leads elsewhere, tapped: the browser's)
            if (asked.hasGesture() && ("https".equals(url.getScheme()))) {
                try {
                    getContext()
                            .startActivity(
                                    new Intent(Intent.ACTION_VIEW, url)
                                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                } catch (ActivityNotFoundException error) {
                    // (no browser here)
                }
            }
            return true;
        }

        @Override
        public void onReceivedError(
                WebView view, WebResourceRequest asked, WebResourceError error) {
            if (asked.isForMainFrame()) main.post(() -> failed(view));
        }

        @Override
        public void onReceivedHttpError(
                WebView view, WebResourceRequest asked, WebResourceResponse answer) {
            if (asked.isForMainFrame()) main.post(() -> failed(view));
        }

        @Override
        public boolean onRenderProcessGone(WebView view, RenderProcessGoneDetail detail) {
            main.post(() -> failed(view));
            return true; // (the app goes on)
        }
    }
}
