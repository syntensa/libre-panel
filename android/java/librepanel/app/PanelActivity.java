package librepanel.app;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ActivityNotFoundException;
import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.TextView;
import android.widget.Toast;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.InetSocketAddress;
import java.net.UnknownHostException;
import java.util.ArrayList;
import java.util.List;

import librepanel.core.Address;
import librepanel.core.Pc;

/**
 * The app's one window: the start, where the PC's address and its code are typed, and the panel,
 * the whole screen. "Back" on the panel opens the menu.
 */
public final class PanelActivity extends Activity implements PanelView.Around {
    private static final String SITE = "https://syntensa.github.io/libre-panel/";

    /** The entry in the manifest that makes the app a home screen: off until somebody wants it. */
    private static final String HOME = "librepanel.app.Home";

    /** From Android 17 on, for an app made for it (targetSdkVersion 37): asked for by its name. */
    private static final String LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK";

    private Screen screen;
    private Keep keep;
    private FrameLayout root;
    /** One of the two is there. */
    private View connect;

    private PanelView panel;
    private boolean started = false;
    /** counts up: an answer to an older try no longer matters */
    private int tries = 0;
    /** What waits for the person's answer about the home network. */
    private Runnable then;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        screen = new Screen(getWindow());
        keep = new Keep(this);
        root = new FrameLayout(this);
        setContentView(root);
        if (Build.VERSION.SDK_INT >= 33) Since33.onBack(this, this::back);
        // (a window made anew comes with the link it was once opened by: that is done)
        if (state != null || !link(getIntent())) start();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        link(intent);
    }

    @Override
    protected void onStart() {
        super.onStart();
        started = true;
        if (panel != null) panel.seen(true);
    }

    @Override
    protected void onStop() {
        started = false;
        if (panel != null) panel.seen(false);
        super.onStop();
    }

    @Override
    protected void onDestroy() {
        tries++;
        if (panel != null) panel.close();
        super.onDestroy();
    }

    @Override
    public void onWindowFocusChanged(boolean has) {
        super.onWindowFocusChanged(has);
        if (has && panel != null) screen.fill(true); // (a dialog brought the bars back)
    }

    @Override
    public void onConfigurationChanged(Configuration now) {
        super.onConfigurationChanged(now); // (turned: the page hears so and tells the PC)
        if (connect != null) column();
    }

    // -- the start ------------------------------------------------------------------------------

    /** The panel where this device is connected, else the way to that. */
    private void start() {
        if (keep.phone() != null) showPanel(false);
        else showConnect(keep.typed(), "", null);
    }

    /**
     * "Open in the app" on the phone's page (phone.js, openInApp): the PC's address and its code.
     * Any page and any app can bring such a link. So it only fills the fields; the person sees
     * where it leads and connects, or does not. What this device is connected with stays until then.
     */
    private boolean link(Intent intent) {
        Uri link = intent == null ? null : intent.getData();
        if (link == null || !"librepanel".equals(link.getScheme()) || !link.isHierarchical()) {
            return false;
        }
        intent.setData(null); // (once: not again when the window is made anew)
        String address = link.getQueryParameter("address");
        String code = link.getQueryParameter("code");
        if (address == null || code == null) return false;
        try {
            showConnect(Address.read(address).toString(), code, null);
            return true;
        } catch (Address.Wrong error) {
            return false;
        }
    }

    private void showConnect(String address, String code, String wrong) {
        if (panel != null) panel.close();
        panel = null;
        tries++;
        screen.fill(false);
        screen.keepOn(false);
        screen.light(100);
        root.removeAllViews();
        connect = getLayoutInflater().inflate(R.layout.connect, root, false);
        root.addView(connect);
        connect.requestApplyInsets(); // (the room the system's bars and the keyboard take)
        column();
        EditText at = connect.findViewById(R.id.address);
        EditText with = connect.findViewById(R.id.code);
        at.setText(address);
        with.setText(code);
        with.setOnEditorActionListener(
                (view, action, event) -> {
                    if (action != EditorInfo.IME_ACTION_GO) return false;
                    connect();
                    return true;
                });
        connect.findViewById(R.id.go).setOnClickListener(view -> connect());
        connect.findViewById(R.id.demo).setOnClickListener(view -> showPanel(true));
        connect.findViewById(R.id.about).setOnClickListener(view -> about());
        wrong(wrong);
        if (!PanelView.canDraw(this)) tooOld();
        else if (!code.isEmpty()) connect.findViewById(R.id.go).requestFocus();
    }

    /** As wide as is good to read, on a tablet too. */
    private void column() {
        View column = connect.findViewById(R.id.column);
        float density = getResources().getDisplayMetrics().density;
        ViewGroup.LayoutParams size = column.getLayoutParams();
        int most = Math.round(400 * density);
        boolean narrow = getResources().getDisplayMetrics().widthPixels <= most + 48 * density;
        size.width = narrow ? ViewGroup.LayoutParams.MATCH_PARENT : most;
        column.setLayoutParams(size);
    }

    private void wrong(String text) {
        if (connect == null) return;
        TextView wrong = connect.findViewById(R.id.wrong);
        wrong.setText(text == null ? "" : text);
        wrong.setVisibility(text == null ? View.GONE : View.VISIBLE);
        Button go = connect.findViewById(R.id.go);
        go.setEnabled(true);
        go.setText(R.string.connect);
    }

    /** This device's part that draws web pages is too old: nothing can be shown until it is not. */
    private void tooOld() {
        wrong(getString(R.string.too_old));
        connect.findViewById(R.id.demo).setEnabled(false);
        Button go = connect.findViewById(R.id.go);
        go.setText(R.string.update);
        // (from Android 7 to 9 Chrome draws the pages of apps as well)
        String part = Build.VERSION.SDK_INT >= 26 ? Since26.webView() : null;
        if (part == null && Build.VERSION.SDK_INT >= 24) part = "com.android.chrome";
        if (part == null) part = "com.google.android.webview";
        Uri store = Uri.parse("market://details?id=" + part);
        go.setOnClickListener(view -> open(new Intent(Intent.ACTION_VIEW, store)));
    }

    /** What was typed, tried. */
    private void connect() {
        EditText at = connect.findViewById(R.id.address);
        EditText with = connect.findViewById(R.id.code);
        Button go = connect.findViewById(R.id.go);
        if (!go.isEnabled()) return;
        Address address;
        try {
            address = Address.read(at.getText().toString());
        } catch (Address.Wrong error) {
            wrong(getString(R.string.wrong_address));
            at.requestFocus();
            return;
        }
        // (the QR code's whole address, pasted, has the code at its end)
        if (!address.code.isEmpty()) {
            at.setText(address.toString());
            with.setText(address.code);
        }
        String code = with.getText().toString().trim();
        if (code.isEmpty()) {
            with.requestFocus();
            return;
        }
        InputMethodManager keys = getSystemService(InputMethodManager.class);
        if (keys != null) keys.hideSoftInputFromWindow(root.getWindowToken(), 0);
        local(() -> pair(address, code));
    }

    private void pair(Address address, String code) {
        if (connect == null) return;
        wrong(null);
        Button go = connect.findViewById(R.id.go);
        go.setEnabled(false);
        go.setText(R.string.connecting);
        int mine = ++tries;
        Thread thread =
                new Thread(
                        () -> {
                            String why;
                            try {
                                InetSocketAddress pc = address.find();
                                Pc.Known phone = Pc.pair(pc, code, Build.MODEL);
                                runOnUiThread(
                                        () -> {
                                            if (mine != tries) return;
                                            keep.connected(address, Address.said(pc), phone);
                                            showPanel(false);
                                            hint();
                                        });
                                return;
                            } catch (Pc.Refused error) {
                                why = error.getMessage(); // (the PC's own words)
                            } catch (UnknownHostException error) {
                                why = getString(R.string.unknown_name);
                            } catch (Address.Wrong error) {
                                why = getString(R.string.wrong_address);
                            } catch (IOException error) {
                                why = getString(R.string.away);
                            }
                            String said = why;
                            runOnUiThread(
                                    () -> {
                                        if (mine == tries) wrong(said);
                                    });
                        },
                        "pair");
        thread.start();
    }

    // -- the panel ----------------------------------------------------------------------------------

    private void showPanel(boolean demo) {
        if (!PanelView.canDraw(this)) {
            showConnect(keep.typed(), "", null);
            return;
        }
        tries++;
        root.removeAllViews();
        connect = null;
        if (panel != null) panel.close();
        panel = new PanelView(this, this);
        root.addView(panel);
        screen.fill(true);
        if (demo) {
            panel.showDemo();
            hint();
        } else {
            PanelView mine = panel;
            local(
                    () -> {
                        if (panel == mine) mine.showPc();
                    });
        }
        if (started) panel.seen(true);
    }

    private void hint() {
        Toast.makeText(this, R.string.menu_hint, Toast.LENGTH_LONG).show();
    }

    @Override
    public Screen screen() {
        return screen;
    }

    @Override
    public void left() {
        showConnect(keep.typed(), "", getString(R.string.unpaired));
    }

    // -- the home network ---------------------------------------------------------------------------

    /**
     * {@code work}, once the app may reach the home network. Until Android 16, and for an app made
     * for Android 16, it may (that is what INTERNET means there); after that the person is asked.
     */
    private void local(Runnable work) {
        if (Build.VERSION.SDK_INT < 37
                || getApplicationInfo().targetSdkVersion < 37
                || checkSelfPermission(LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED) {
            work.run();
            return;
        }
        then = work;
        new AlertDialog.Builder(this)
                .setMessage(R.string.local_why)
                .setPositiveButton(
                        R.string.go_on,
                        (dialog, which) -> requestPermissions(new String[] {LOCAL_NETWORK}, 1))
                .setCancelable(false)
                .show();
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] names, int[] answers) {
        Runnable work = then;
        then = null;
        if (work == null) return;
        if (answers.length > 0 && answers[0] == PackageManager.PERMISSION_GRANTED) {
            work.run();
            return;
        }
        Uri own = Uri.fromParts("package", getPackageName(), null);
        if (panel != null) showConnect(keep.typed(), "", null);
        wrong(getString(R.string.local_no));
        new AlertDialog.Builder(this)
                .setMessage(R.string.local_no)
                .setNegativeButton(R.string.close, null)
                .setPositiveButton(
                        R.string.local_settings,
                        (dialog, which) ->
                                open(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, own)))
                .show();
    }

    // -- the menu ---------------------------------------------------------------------------------------

    @Override
    @SuppressWarnings("deprecation") // (what Android before 13 calls)
    public void onBackPressed() {
        back();
    }

    private void back() {
        if (panel != null) menu();
        else if (keep.phone() != null) showPanel(false);
        else finish();
    }

    private void menu() {
        List<String> names = new ArrayList<>();
        List<Runnable> does = new ArrayList<>();
        boolean demo = panel.showsDemo();
        names.add(getString(demo ? R.string.menu_end_demo : R.string.menu_connect));
        does.add(demo ? this::start : () -> showConnect(keep.typed(), "", null));
        if (!demo) {
            names.add(getString(R.string.menu_saver));
            does.add(this::saver);
            names.add(getString(isHome() ? R.string.menu_home_off : R.string.menu_home));
            does.add(isHome() ? () -> home(false) : this::askHome);
        }
        if (isHome()) {
            // (as the home screen the app is all there is: the way out of it)
            names.add(getString(R.string.menu_settings));
            does.add(() -> open(new Intent(Settings.ACTION_SETTINGS)));
        }
        names.add(getString(R.string.about));
        does.add(this::about);
        new AlertDialog.Builder(this)
                .setTitle(R.string.app_name)
                .setItems(names.toArray(new String[0]), (dialog, which) -> does.get(which).run())
                .setNegativeButton(R.string.close, null)
                .show();
    }

    private void saver() {
        explained(
                R.string.saver_why,
                () -> {
                    if (!open(new Intent(Settings.ACTION_DREAM_SETTINGS))) {
                        open(new Intent(Settings.ACTION_DISPLAY_SETTINGS));
                    }
                });
    }

    private ComponentName homeEntry() {
        return new ComponentName(this, HOME);
    }

    private boolean isHome() {
        return getPackageManager().getComponentEnabledSetting(homeEntry())
                == PackageManager.COMPONENT_ENABLED_STATE_ENABLED;
    }

    private void askHome() {
        explained(
                R.string.home_why,
                () -> {
                    home(true);
                    open(new Intent(Settings.ACTION_HOME_SETTINGS));
                });
    }

    private void home(boolean on) {
        getPackageManager()
                .setComponentEnabledSetting(
                        homeEntry(),
                        on
                                ? PackageManager.COMPONENT_ENABLED_STATE_ENABLED
                                : PackageManager.COMPONENT_ENABLED_STATE_DEFAULT,
                        PackageManager.DONT_KILL_APP);
    }

    private void explained(int why, Runnable then) {
        new AlertDialog.Builder(this)
                .setMessage(why)
                .setNegativeButton(R.string.cancel, null)
                .setPositiveButton(R.string.go_on, (dialog, which) -> then.run())
                .show();
    }

    private boolean open(Intent intent) {
        try {
            startActivity(intent);
            return true;
        } catch (ActivityNotFoundException | SecurityException error) {
            return false; // (not on this device)
        }
    }

    private void about() {
        String version = "";
        try {
            version = getPackageManager().getPackageInfo(getPackageName(), 0).versionName;
        } catch (PackageManager.NameNotFoundException error) {
            // (it is this app)
        }
        String german = getString(R.string.privacy).equals("Datenschutz") ? "de/" : "";
        new AlertDialog.Builder(this)
                .setTitle(getString(R.string.app_name) + " · " + getString(R.string.version, version))
                .setMessage(R.string.about_text)
                .setPositiveButton(
                        R.string.website,
                        (dialog, which) ->
                                open(new Intent(Intent.ACTION_VIEW, Uri.parse(SITE + german))))
                .setNegativeButton(
                        R.string.privacy,
                        (dialog, which) ->
                                open(
                                        new Intent(
                                                Intent.ACTION_VIEW,
                                                Uri.parse(SITE + german + "android-privacy.html"))))
                .setNeutralButton(R.string.licences, (dialog, which) -> licences())
                .show();
    }

    /** The licence of the app and those of what it carries, from its own files. */
    private void licences() {
        String text;
        try (InputStream file = getAssets().open("licences.txt")) {
            ByteArrayOutputStream all = new ByteArrayOutputStream();
            byte[] some = new byte[8192];
            for (int count; (count = file.read(some)) >= 0; ) all.write(some, 0, count);
            text = all.toString("UTF-8");
        } catch (IOException error) {
            return;
        }
        new AlertDialog.Builder(this)
                .setTitle(R.string.licences)
                .setMessage(text)
                .setPositiveButton(R.string.close, null)
                .show();
    }
}
