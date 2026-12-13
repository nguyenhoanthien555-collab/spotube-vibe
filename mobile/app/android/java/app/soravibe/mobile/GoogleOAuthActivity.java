package app.soravibe.mobile;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;

public final class GoogleOAuthActivity extends Activity {
    private static final String EXTRA_AUTH_URL = "auth_url";
    private static final String REDIRECT_SCHEME_PREFIX = "com.googleusercontent.apps.";
    private static final String CUSTOM_TABS_SESSION = "android.support.customtabs.extra.SESSION";
    private static final String CUSTOM_TABS_TOOLBAR_COLOR = "android.support.customtabs.extra.TOOLBAR_COLOR";
    private static final String CUSTOM_TABS_TITLE_VISIBILITY = "android.support.customtabs.extra.TITLE_VISIBILITY";
    private static final String CUSTOM_TABS_SERVICE_ACTION = "android.support.customtabs.action.CustomTabsService";
    private static final String CHROME_PACKAGE = "com.android.chrome";
    private static final int TOOLBAR_COLOR_DARK = 0xFF0E1016;
    private static final int TITLE_VISIBILITY_SHOW = 1;

    private static final String STATE_AWAITING = "sora_oauth_awaiting";
    private static final String STATE_PAUSED = "sora_oauth_paused";
    private static final String STATE_DELIVERED = "sora_oauth_delivered";

    static {
        System.loadLibrary("sora_mobile");
    }

    private static native void onOAuthRedirect(String redirectUrl);
    private static native void onOAuthCancelled();

    private boolean awaitingBrowserReturn;
    private boolean pausedForBrowser;
    private boolean delivered;

    @Override
    protected void onCreate(Bundle savedState) {
        super.onCreate(savedState);
        if (savedState != null) {
            awaitingBrowserReturn = savedState.getBoolean(STATE_AWAITING, false);
            pausedForBrowser = savedState.getBoolean(STATE_PAUSED, false);
            delivered = savedState.getBoolean(STATE_DELIVERED, false);
        }
        if (handleRedirectIntent(getIntent())) {
            return;
        }
        if (delivered) {
            finish();
            return;
        }
        if (awaitingBrowserReturn) {
            return;
        }
        String authUrl = getIntent() != null ? getIntent().getStringExtra(EXTRA_AUTH_URL) : null;
        if (authUrl == null || authUrl.trim().isEmpty()) {
            deliverCancel();
            bringSoraToFront();
            finish();
            return;
        }
        launchBrowser(authUrl);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        if (handleRedirectIntent(intent)) {
            return;
        }
        if (!awaitingBrowserReturn && !delivered && intent != null) {
            String authUrl = intent.getStringExtra(EXTRA_AUTH_URL);
            if (authUrl != null && !authUrl.trim().isEmpty()) {
                launchBrowser(authUrl);
            }
        }
    }

    @Override
    protected void onSaveInstanceState(Bundle outState) {
        super.onSaveInstanceState(outState);
        outState.putBoolean(STATE_AWAITING, awaitingBrowserReturn);
        outState.putBoolean(STATE_PAUSED, pausedForBrowser);
        outState.putBoolean(STATE_DELIVERED, delivered);
    }

    @Override
    protected void onPause() {
        if (awaitingBrowserReturn && !delivered) {
            pausedForBrowser = true;
        }
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (pausedForBrowser && !delivered) {
            awaitingBrowserReturn = false;
            pausedForBrowser = false;
            deliverCancel();
            bringSoraToFront();
            finish();
        }
    }

    @Override
    protected void onDestroy() {
        if (isFinishing()) {
            deliverCancel();
        }
        super.onDestroy();
    }

    private void launchBrowser(String authUrl) {
        Intent viewIntent = new Intent(Intent.ACTION_VIEW, Uri.parse(authUrl));
        Bundle customTabsExtras = new Bundle();
        customTabsExtras.putBinder(CUSTOM_TABS_SESSION, null);
        customTabsExtras.putInt(CUSTOM_TABS_TOOLBAR_COLOR, TOOLBAR_COLOR_DARK);
        customTabsExtras.putInt(CUSTOM_TABS_TITLE_VISIBILITY, TITLE_VISIBILITY_SHOW);
        viewIntent.putExtras(customTabsExtras);

        Intent chromeProbe = new Intent(viewIntent).setPackage(CHROME_PACKAGE);
        Intent serviceProbe = new Intent(CUSTOM_TABS_SERVICE_ACTION).setPackage(CHROME_PACKAGE);
        if (chromeProbe.resolveActivity(getPackageManager()) != null
                || getPackageManager().resolveService(serviceProbe, 0) != null) {
            viewIntent.setPackage(CHROME_PACKAGE);
        }

        awaitingBrowserReturn = true;
        pausedForBrowser = false;
        try {
            startActivity(viewIntent);
        } catch (RuntimeException primaryError) {
            if (viewIntent.getPackage() != null) {
                viewIntent.setPackage(null);
                try {
                    startActivity(viewIntent);
                    return;
                } catch (RuntimeException fallbackError) {
                    // Fallback browser launch also failed; report cancellation below.
                }
            }
            awaitingBrowserReturn = false;
            deliverCancel();
            bringSoraToFront();
            finish();
        }
    }

    private boolean handleRedirectIntent(Intent intent) {
        if (intent == null || !Intent.ACTION_VIEW.equals(intent.getAction())) {
            return false;
        }
        Uri data = intent.getData();
        if (data == null) {
            return false;
        }
        String scheme = data.getScheme();
        if (scheme == null || !scheme.startsWith(REDIRECT_SCHEME_PREFIX)) {
            return false;
        }
        awaitingBrowserReturn = false;
        pausedForBrowser = false;
        if (!delivered) {
            delivered = true;
            onOAuthRedirect(data.toString());
        }
        bringSoraToFront();
        finish();
        return true;
    }

    private void deliverCancel() {
        if (!delivered) {
            delivered = true;
            onOAuthCancelled();
        }
    }

    private void bringSoraToFront() {
        try {
            Intent sora = new Intent(this, android.app.NativeActivity.class)
                    .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            startActivity(sora);
        } catch (RuntimeException ignored) {
        }
    }
}
