package io.github.kiriailabs.veilgate;

import android.content.SharedPreferences;
import android.net.Uri;
import android.util.Base64;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.security.SecureRandom;

/**
 * Single sign-on in the phone's browser, because providers such as Google refuse
 * to run inside an app. The browser returns only a code; the server trades it for
 * the session once this app shows the secret whose digest it sent at the start.
 */
final class SignIn {
    private static final String START = "/v1/veilgate/auth/oidc/start";
    private static final int FLAGS = Base64.URL_SAFE | Base64.NO_PADDING | Base64.NO_WRAP;

    private final SharedPreferences prefs;

    SignIn(SharedPreferences prefs) {
        this.prefs = prefs;
    }

    static boolean starts(Uri url) {
        String path = url.getPath();
        return path != null && path.endsWith(START);
    }

    /** The address to open in the browser. Kept on disk: the app may be closed meanwhile. */
    Uri begin(Uri url) {
        byte[] random = new byte[32];
        new SecureRandom().nextBytes(random);
        String secret = Base64.encodeToString(random, FLAGS);
        prefs.edit()
                .putString("sso_secret", secret)
                .putString("sso_browser", url.getQueryParameter("browser"))
                .apply();
        return url.buildUpon().appendQueryParameter("app", digest(secret)).build();
    }

    /** A page that finishes the sign-in, or null when this app did not start one. */
    String finish(Uri back) {
        String code = back.getQueryParameter("code");
        String secret = prefs.getString("sso_secret", null);
        String browser = prefs.getString("sso_browser", null);
        if (secret == null || browser == null || !plain(code) || !plain(browser)) return null;
        prefs.edit().remove("sso_secret").remove("sso_browser").apply();
        return "<!doctype html><meta name=color-scheme content='light dark'>"
                + "<form method=post action='/v1/veilgate/auth/oidc/app'>"
                + "<input type=hidden name=code value='" + code + "'>"
                + "<input type=hidden name=verifier value='" + secret + "'></form>"
                + "<script>sessionStorage.setItem('veilgate-sso-browser','" + browser + "');"
                + "document.forms[0].submit()</script>";
    }

    private static boolean plain(String value) {
        return value != null && value.matches("[A-Za-z0-9_-]{16,64}");
    }

    private static String digest(String secret) {
        try {
            byte[] bytes = secret.getBytes(StandardCharsets.US_ASCII);
            return Base64.encodeToString(MessageDigest.getInstance("SHA-256").digest(bytes), FLAGS);
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }
}
