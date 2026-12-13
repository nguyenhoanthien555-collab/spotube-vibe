package app.soravibe.mobile;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Color;
import android.graphics.Typeface;
import android.os.Bundle;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.ViewGroup;
import android.webkit.CookieManager;
import android.webkit.WebChromeClient;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;
import java.util.LinkedHashMap;
import java.util.Map;

public final class YtmLoginActivity extends Activity {
    private static final String LOGIN_URL =
            "https://accounts.google.com/ServiceLogin?service=youtube&uilel=3&passive=true&continue=https%3A%2F%2Fmusic.youtube.com%2F&hl=vi";

    static {
        System.loadLibrary("sora_mobile");
    }

    private static native void onCookies(String cookieHeader);
    private static native void onCancelled();

    private WebView webView;
    private boolean delivered;

    public static void clearCookies() {
        try {
            CookieManager cm = CookieManager.getInstance();
            cm.removeAllCookies(null);
            cm.flush();
        } catch (RuntimeException ignored) {
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(Color.parseColor("#11131a"));
        root.setFitsSystemWindows(true);

        int padH = dp(12);
        int padV = dp(8);
        LinearLayout topBar = new LinearLayout(this);
        topBar.setOrientation(LinearLayout.HORIZONTAL);
        topBar.setGravity(Gravity.CENTER_VERTICAL);
        topBar.setBackgroundColor(Color.parseColor("#171923"));
        topBar.setPadding(padH, padV, padH, padV);

        Button cancelBtn = makeBarButton("H\u1ee7y", "#252936", "#e2e8f0");
        cancelBtn.setOnClickListener(v -> cancelAndClose());

        TextView title = new TextView(this);
        title.setText("\u0110\u0103ng nh\u1eadp YouTube Music");
        title.setTextColor(Color.WHITE);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        title.setGravity(Gravity.CENTER);
        title.setPadding(dp(8), 0, dp(8), 0);
        LinearLayout.LayoutParams titleLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);

        Button doneBtn = makeBarButton("Xong", "#7c83f7", "#0b0d14");
        doneBtn.setOnClickListener(v -> {
            String cookies = extractSessionCookies();
            if (cookies != null) {
                deliverAndClose(cookies);
            } else {
                Toast.makeText(this, "Vui l\u00f2ng ho\u00e0n t\u1ea5t \u0111\u0103ng nh\u1eadp Google tr\u01b0\u1edbc", Toast.LENGTH_SHORT).show();
            }
        });

        topBar.addView(cancelBtn);
        topBar.addView(title, titleLp);
        topBar.addView(doneBtn);

        webView = new WebView(this);
        WebSettings ws = webView.getSettings();
        ws.setJavaScriptEnabled(true);
        ws.setDomStorageEnabled(true);
        ws.setDatabaseEnabled(true);
        String ua = ws.getUserAgentString();
        if (ua != null) {
            // Strip "; wv" and WebView marker so Google Accounts allows sign-in natively.
            ua = ua.replace("; wv", "").replace("Version/4.0 ", "");
            ws.setUserAgentString(ua);
        }

        CookieManager cm = CookieManager.getInstance();
        cm.setAcceptCookie(true);
        cm.setAcceptThirdPartyCookies(webView, true);

        webView.setWebChromeClient(new WebChromeClient());
        webView.setWebViewClient(new WebViewClient() {
            @Override
            public void onPageFinished(WebView view, String url) {
                super.onPageFinished(view, url);
                if (!delivered && url != null && url.startsWith("https://music.youtube.com")) {
                    String cookies = extractSessionCookies();
                    if (cookies != null) {
                        deliverAndClose(cookies);
                    }
                }
            }
        });

        root.addView(topBar, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        root.addView(webView, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        setContentView(root);
        webView.loadUrl(LOGIN_URL);
    }

    private Button makeBarButton(String label, String bgHex, String fgHex) {
        Button btn = new Button(this);
        btn.setText(label);
        btn.setAllCaps(false);
        btn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        btn.setTypeface(Typeface.DEFAULT_BOLD);
        btn.setTextColor(Color.parseColor(fgHex));
        btn.setBackgroundColor(Color.parseColor(bgHex));
        btn.setPadding(dp(12), dp(6), dp(12), dp(6));
        btn.setMinimumHeight(dp(36));
        btn.setMinHeight(dp(36));
        btn.setMinimumWidth(0);
        btn.setMinWidth(0);
        return btn;
    }

    private int dp(int value) {
        return Math.round(TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, value, getResources().getDisplayMetrics()));
    }

    private String extractSessionCookies() {
        CookieManager cm = CookieManager.getInstance();
        Map<String, String> merged = new LinkedHashMap<>();
        for (String origin : new String[]{"https://youtube.com", "https://music.youtube.com"}) {
            String raw = cm.getCookie(origin);
            if (raw == null || raw.trim().isEmpty()) continue;
            for (String part : raw.split(";")) {
                String trimmed = part.trim();
                int eq = trimmed.indexOf('=');
                if (eq > 0) {
                    merged.put(trimmed.substring(0, eq).trim(), trimmed.substring(eq + 1).trim());
                }
            }
        }
        String sapisid = merged.get("__Secure-3PAPISID");
        if (sapisid == null || sapisid.isEmpty()) {
            sapisid = merged.get("SAPISID");
        }
        if (sapisid == null || sapisid.isEmpty()) {
            return null;
        }
        StringBuilder out = new StringBuilder();
        for (Map.Entry<String, String> entry : merged.entrySet()) {
            if (out.length() > 0) out.append("; ");
            out.append(entry.getKey()).append('=').append(entry.getValue());
        }
        return out.toString();
    }

    private void deliverAndClose(String cookieHeader) {
        if (delivered) return;
        delivered = true;
        CookieManager.getInstance().flush();
        onCookies(cookieHeader);
        bringSoraToFront();
        finish();
    }

    private void cancelAndClose() {
        if (!delivered) {
            delivered = true;
            onCancelled();
        }
        bringSoraToFront();
        finish();
    }

    private void bringSoraToFront() {
        try {
            Intent sora = new Intent(this, android.app.NativeActivity.class)
                    .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            startActivity(sora);
        } catch (RuntimeException ignored) {
        }
    }

    @Override
    public void onBackPressed() {
        if (webView != null && webView.canGoBack()) {
            webView.goBack();
        } else {
            cancelAndClose();
        }
    }

    @Override
    protected void onDestroy() {
        if (!delivered) {
            delivered = true;
            onCancelled();
        }
        if (webView != null) {
            webView.destroy();
            webView = null;
        }
        super.onDestroy();
    }
}
