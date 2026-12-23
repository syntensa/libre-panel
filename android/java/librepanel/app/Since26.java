package librepanel.app;

import android.annotation.TargetApi;
import android.content.pm.PackageInfo;
import android.webkit.WebView;

/** What Android can from version 8 on. (build.py lets only a class of such a name use it.) */
@TargetApi(26)
final class Since26 {
    private Since26() {}

    /** The app that draws web pages here: the one to update. */
    static String webView() {
        PackageInfo found = WebView.getCurrentWebViewPackage();
        return found == null ? null : found.packageName;
    }
}
