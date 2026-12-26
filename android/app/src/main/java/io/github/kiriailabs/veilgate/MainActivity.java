package io.github.kiriailabs.veilgate;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageInfo;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.util.Base64;
import android.view.View;
import android.view.ViewTreeObserver;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.webkit.JavascriptInterface;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.TextView;
import android.widget.Toast;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** The dashboard of one Veilgate server, full screen. */
public final class MainActivity extends Activity {
    private static final String CHANGE_SERVER = "io.github.kiriailabs.veilgate.CHANGE_SERVER";
    private static final int PICK_FILE = 1;
    private static final int SAVE_FILE = 2;
    /** The splash screen never waits longer than this for the page. */
    private static final long SPLASH_MS = 1500;
    /** A page that is lost twice within this time is not started a third time. */
    private static final long AGAIN_MS = 60_000;
    /** The first with light-dark() in style sheets. */
    private static final int OLDEST_WEB_VIEW = 123;
    private static final Pattern RGB = Pattern.compile("rgba?\\((\\d+), (\\d+), (\\d+).*");

    private SharedPreferences prefs;
    private SignIn signIn;
    private FrameLayout root;
    private WebView web;
    private View panel;
    private String server;
    private boolean painted;
    private boolean failed;
    private boolean forgetHistory;
    private long lostPage;
    /** The panel asks for the server, so nothing the page does may take it away. */
    private boolean asking;
    private int problem;
    private ValueCallback<Uri[]> picking;
    private byte[] saving;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        prefs = getSharedPreferences("app", MODE_PRIVATE);
        signIn = new SignIn(prefs);
        server = prefs.getString("server", BuildConfig.SERVER);
        root = new FrameLayout(this);
        root.setBackgroundColor(getColor(R.color.page));
        setContentView(root);
        keepClearOfBars();
        waitForPage();
        colourBars(getColor(R.color.page));
        if (!open(getIntent())) home();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        open(intent);
    }

    /** Whether the intent asked for something other than the dashboard. */
    private boolean open(Intent intent) {
        if (CHANGE_SERVER.equals(intent.getAction())) {
            askForServer();
            return true;
        }
        Uri data = intent.getData();
        if (data == null || !"veilgate".equals(data.getScheme()) || server.isEmpty()) return false;
        String page = signIn.finish(data);
        if (page == null) return false;
        closePanel();
        forgetHistory = true;
        web().loadDataWithBaseURL(server + "/", page, "text/html", "utf-8", null);
        return true;
    }

    private void home() {
        if (server.isEmpty()) {
            askForServer();
        } else if (tooOld()) {
            showProblem(R.string.old_web_view);
        } else {
            closePanel();
            web().loadUrl(server + "/");
        }
    }

    // The page

    @SuppressLint({"SetJavaScriptEnabled", "AddJavascriptInterface"}) // Only our own server is ever shown.
    private WebView web() {
        if (web != null) return web;
        web = new WebView(this);
        web.setBackgroundColor(getColor(R.color.page));
        web.setOverScrollMode(View.OVER_SCROLL_NEVER);
        WebSettings settings = web.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        web.addJavascriptInterface(new Bridge(), "VeilgateApp");
        web.setWebViewClient(new Client());
        web.setWebChromeClient(new Chrome());
        root.addView(web, 0, new FrameLayout.LayoutParams(-1, -1));
        return web;
    }

    /** Whether Android's web view cannot show the dashboard's colours. */
    private static boolean tooOld() {
        PackageInfo info = WebView.getCurrentWebViewPackage();
        if (info == null || info.versionName == null) return false;
        Matcher major = Pattern.compile("^(\\d+)\\.").matcher(info.versionName);
        return major.find() && Integer.parseInt(major.group(1)) < OLDEST_WEB_VIEW;
    }

    private void dropWeb() {
        if (web == null) return;
        root.removeView(web);
        web.destroy();
        web = null;
    }

    private boolean ours(Uri url) {
        Uri home = Uri.parse(server);
        return home.getScheme() != null
                && home.getScheme().equals(url.getScheme())
                && home.getAuthority() != null
                && home.getAuthority().equalsIgnoreCase(url.getAuthority());
    }

    private final class Client extends WebViewClient {
        @Override
        public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
            Uri url = request.getUrl();
            if (!ours(url)) {
                openOutside(url, false);
                return true;
            }
            if (!SignIn.starts(url)) return false;
            openOutside(signIn.begin(url), true);
            return true;
        }

        @Override
        public void onPageStarted(WebView view, String url, Bitmap icon) {
            failed = false;
        }

        @Override
        public void onPageCommitVisible(WebView view, String url) {
            painted = true;
        }

        @Override
        public void onPageFinished(WebView view, String url) {
            painted = true;
            if (failed) return;
            view.evaluateJavascript(Page.SETUP, null);
            if (forgetHistory && url.contains("#")) {
                forgetHistory = false;
                view.clearHistory();
            }
        }

        @Override
        public void onReceivedError(WebView view, WebResourceRequest request, WebResourceError error) {
            if (request.isForMainFrame()) showProblem(R.string.offline);
        }

        @Override
        public void onReceivedHttpError(
                WebView view, WebResourceRequest request, WebResourceResponse response) {
            if (request.isForMainFrame() && response.getStatusCode() >= 500) showProblem(R.string.offline);
        }

        @Override
        public boolean onRenderProcessGone(WebView view, RenderProcessGoneDetail detail) {
            dropWeb();
            if (asking) return true;
            // Android may end the page to free memory; start it again. One that
            // keeps failing would only fail again, so then the person decides.
            long now = SystemClock.elapsedRealtime();
            boolean again = lostPage != 0 && now - lostPage < AGAIN_MS;
            lostPage = now;
            if (again) showProblem(R.string.page_failed);
            else home();
            return true;
        }
    }

    private final class Chrome extends WebChromeClient {
        @Override
        public boolean onShowFileChooser(
                WebView view, ValueCallback<Uri[]> callback, FileChooserParams params) {
            if (picking != null) picking.onReceiveValue(null);
            picking = callback;
            try {
                startActivityForResult(params.createIntent(), PICK_FILE);
            } catch (ActivityNotFoundException e) {
                picking = null;
                say(R.string.no_app);
                return false;
            }
            return true;
        }
    }

    /** What the page can ask of the app. Called on a thread of the WebView. */
    private final class Bridge {
        @JavascriptInterface
        public void colour(String css) {
            Matcher rgb = RGB.matcher(css);
            if (!rgb.matches()) return;
            int colour = Color.rgb(
                    Integer.parseInt(rgb.group(1)),
                    Integer.parseInt(rgb.group(2)),
                    Integer.parseInt(rgb.group(3)));
            runOnUiThread(() -> {
                if (panel == null) colourBars(colour);
            });
        }

        @JavascriptInterface
        public void save(String name, String type, String base64) {
            byte[] content = Base64.decode(base64, Base64.DEFAULT);
            runOnUiThread(() -> {
                saving = content;
                Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT)
                        .addCategory(Intent.CATEGORY_OPENABLE)
                        .setType(type.replaceAll(";.*", ""))
                        .putExtra(Intent.EXTRA_TITLE, name);
                try {
                    startActivityForResult(intent, SAVE_FILE);
                } catch (ActivityNotFoundException e) {
                    saving = null;
                    say(R.string.no_app);
                }
            });
        }
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (request == PICK_FILE && picking != null) {
            picking.onReceiveValue(WebChromeClient.FileChooserParams.parseResult(result, data));
            picking = null;
        } else if (request == SAVE_FILE) {
            byte[] content = saving;
            saving = null;
            if (result != RESULT_OK || data == null || data.getData() == null) return;
            Uri target = data.getData();
            new Thread(() -> {
                boolean done = content != null && write(target, content);
                runOnUiThread(() -> say(done ? R.string.saved : R.string.not_saved));
            }).start();
        }
    }

    private boolean write(Uri target, byte[] content) {
        try (OutputStream out = getContentResolver().openOutputStream(target, "wt")) {
            if (out == null) return false;
            out.write(content);
            return true;
        } catch (IOException | SecurityException e) {
            return false;
        }
    }

    private void openOutside(Uri url, boolean overApp) {
        String scheme = url.getScheme();
        if (!List.of("https", "http", "mailto", "tel").contains(String.valueOf(scheme))) return;
        Intent intent = new Intent(Intent.ACTION_VIEW, url).addCategory(Intent.CATEGORY_BROWSABLE);
        if (overApp) {
            // A browser tab over the app, where the browser supports it.
            Bundle session = new Bundle();
            session.putBinder("android.support.customtabs.extra.SESSION", null);
            intent.putExtras(session);
        }
        try {
            startActivity(intent);
        } catch (ActivityNotFoundException e) {
            say(R.string.no_app);
        }
    }

    @Override
    @SuppressWarnings("deprecation") // The replacement needs Android 13.
    public void onBackPressed() {
        if (panel != null || web == null) {
            if (panel != null && web != null && !failed) closePanel();
            else if (asking && !server.isEmpty()) home();
            else moveTaskToBack(true);
            return;
        }
        web.evaluateJavascript(Page.BACK, closed -> {
            if ("true".equals(closed) || web == null) return;
            if (web.canGoBack()) web.goBack();
            else moveTaskToBack(true);
        });
    }

    // Screens of the app's own

    private void showProblem(int text) {
        failed = true;
        if (asking) return;
        problem = text;
        show(text, R.string.retry);
        panel.findViewById(R.id.address).setVisibility(View.GONE);
        panel.findViewById(R.id.go).setOnClickListener(v -> home());
        panel.findViewById(R.id.other).setOnClickListener(v -> askForServer());
    }

    private void askForServer() {
        show(R.string.server_title, R.string.connect);
        asking = true;
        panel.findViewById(R.id.other).setVisibility(View.GONE);
        EditText address = panel.findViewById(R.id.address);
        address.setText(server);
        View.OnClickListener go = v -> connect(address.getText().toString());
        panel.findViewById(R.id.go).setOnClickListener(go);
        address.setOnEditorActionListener((v, action, event) -> {
            go.onClick(v);
            return true;
        });
    }

    private void connect(String typed) {
        String text = typed.trim().replaceAll("/+$", "");
        if (!text.contains("://")) text = "https://" + text;
        Uri url = Uri.parse(text);
        boolean near = "http".equals(url.getScheme())
                && List.of("localhost", "127.0.0.1").contains(String.valueOf(url.getHost()));
        TextView answer = panel.findViewById(R.id.problem);
        if (url.getHost() == null || !("https".equals(url.getScheme()) || near)) {
            answer.setText(R.string.not_https);
            return;
        }
        String next = url.getScheme() + "://" + url.getAuthority();
        View asked = panel;
        Button go = panel.findViewById(R.id.go);
        go.setEnabled(false);
        answer.setText(R.string.connecting);
        new Thread(() -> {
            boolean found = isVeilgate(next);
            runOnUiThread(() -> {
                if (panel != asked || isDestroyed()) return;
                go.setEnabled(true);
                if (!found) {
                    answer.setText(R.string.not_veilgate);
                    return;
                }
                server = next;
                prefs.edit().putString("server", next).apply();
                dropWeb();
                home();
            });
        }).start();
    }

    private static boolean isVeilgate(String address) {
        HttpURLConnection link = null;
        try {
            link = (HttpURLConnection) new URL(address + "/v1/veilgate/auth/status").openConnection();
            link.setConnectTimeout(10_000);
            link.setReadTimeout(10_000);
            if (link.getResponseCode() != 200) return false;
            try (InputStream in = link.getInputStream()) {
                byte[] start = new byte[2048];
                int length = Math.max(in.read(start), 0);
                return new String(start, 0, length, StandardCharsets.UTF_8).contains("accounts_enabled");
            }
        } catch (IOException e) {
            return false;
        } finally {
            if (link != null) link.disconnect();
        }
    }

    private void show(int title, int action) {
        closePanel();
        painted = true;
        panel = getLayoutInflater().inflate(R.layout.panel, root, false);
        ((TextView) panel.findViewById(R.id.title)).setText(title);
        ((Button) panel.findViewById(R.id.go)).setText(action);
        root.addView(panel, new FrameLayout.LayoutParams(-1, -1));
        if (web != null) web.setVisibility(View.INVISIBLE);
        colourBars(getColor(R.color.page));
    }

    private void closePanel() {
        if (panel == null) return;
        root.removeView(panel);
        panel = null;
        asking = false;
        if (web != null) web.setVisibility(View.VISIBLE);
    }

    /** The page follows a change to dark by itself; the panel is made again. */
    @Override
    public void onConfigurationChanged(Configuration config) {
        super.onConfigurationChanged(config);
        if (web != null) web.setBackgroundColor(getColor(R.color.page));
        if (asking) {
            CharSequence typed = ((EditText) panel.findViewById(R.id.address)).getText();
            askForServer();
            ((EditText) panel.findViewById(R.id.address)).setText(typed);
        } else if (panel != null) {
            showProblem(problem);
        }
    }

    // The edges of the screen

    private void keepClearOfBars() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return;
        getWindow().setDecorFitsSystemWindows(false);
        root.setOnApplyWindowInsetsListener((view, insets) -> {
            Insets edge = insets.getInsets(WindowInsets.Type.systemBars()
                    | WindowInsets.Type.displayCutout()
                    | WindowInsets.Type.ime());
            view.setPadding(edge.left, edge.top, edge.right, edge.bottom);
            return WindowInsets.CONSUMED;
        });
    }

    @SuppressWarnings("deprecation") // For Android 10 and older.
    private void colourBars(int colour) {
        root.setBackgroundColor(colour);
        getWindow().setStatusBarColor(colour);
        getWindow().setNavigationBarColor(colour);
        boolean light = Color.luminance(colour) > 0.5f;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            int both = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                    | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            WindowInsetsController bars = getWindow().getInsetsController();
            if (bars != null) bars.setSystemBarsAppearance(light ? both : 0, both);
        } else {
            int both = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
            getWindow().getDecorView().setSystemUiVisibility(light ? both : 0);
        }
    }

    /** Holds the splash screen until the page has something to show. */
    private void waitForPage() {
        root.postDelayed(() -> painted = true, SPLASH_MS);
        root.getViewTreeObserver().addOnPreDrawListener(new ViewTreeObserver.OnPreDrawListener() {
            @Override
            public boolean onPreDraw() {
                if (painted) root.getViewTreeObserver().removeOnPreDrawListener(this);
                else root.postInvalidateDelayed(16);
                return painted;
            }
        });
    }

    private void say(int text) {
        Toast.makeText(this, text, Toast.LENGTH_SHORT).show();
    }

    @Override
    protected void onDestroy() {
        dropWeb();
        super.onDestroy();
    }
}
