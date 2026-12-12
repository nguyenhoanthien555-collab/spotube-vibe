package app.soravibe.mobile;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Color;
import android.net.Uri;
import android.os.Bundle;
import android.view.Gravity;
import android.view.ViewGroup;
import android.webkit.WebChromeClient;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

public final class YouTubeActivity extends Activity {
    private WebView player;

    @Override
    protected void onCreate(Bundle savedState) {
        super.onCreate(savedState);
        String videoId = getIntent().getStringExtra("videoId");
        if (videoId == null || !videoId.matches("[A-Za-z0-9_-]{11}")) {
            finish();
            return;
        }

        int background = Color.rgb(11, 11, 13);
        getWindow().setStatusBarColor(background);
        getWindow().setNavigationBarColor(background);
        LinearLayout layout = new LinearLayout(this);
        layout.setOrientation(LinearLayout.VERTICAL);
        layout.setFitsSystemWindows(true);
        layout.setBackgroundColor(background);

        LinearLayout toolbar = new LinearLayout(this);
        toolbar.setGravity(Gravity.CENTER_VERTICAL);
        Button back = new Button(this);
        back.setText("Quay l\u1ea1i");
        back.setAllCaps(false);
        back.setOnClickListener(view -> finish());
        toolbar.addView(back);

        TextView title = new TextView(this);
        title.setText(getIntent().getStringExtra("title"));
        title.setTextColor(Color.WHITE);
        title.setTextSize(16);
        title.setMaxLines(2);
        toolbar.addView(title, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));

        Button external = new Button(this);
        external.setText("YouTube");
        external.setAllCaps(false);
        external.setOnClickListener(view -> openYouTube(videoId));
        toolbar.addView(external);
        layout.addView(toolbar);

        player = new WebView(this);
        player.setBackgroundColor(background);
        player.getSettings().setJavaScriptEnabled(true);
        player.getSettings().setDomStorageEnabled(true);
        player.getSettings().setAllowFileAccess(false);
        player.getSettings().setAllowContentAccess(false);
        player.getSettings().setMediaPlaybackRequiresUserGesture(true);
        player.setWebViewClient(new WebViewClient());
        player.setWebChromeClient(new WebChromeClient());
        layout.addView(player, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1));
        setContentView(layout);

        String origin = "https://" + getPackageName();
        String html = "<!doctype html><meta name=viewport content='width=device-width,initial-scale=1'>"
            + "<style>html,body{margin:0;height:100%;background:#0b0b0d}"
            + "body{display:grid;place-items:center}iframe{border:0;width:100%;min-height:200px;aspect-ratio:16/9}</style>"
            + "<iframe id='sora-player' title='Tr\u00ecnh ph\u00e1t YouTube' referrerpolicy='strict-origin-when-cross-origin' "
            + "allow='autoplay;encrypted-media;picture-in-picture' src='https://www.youtube.com/embed/"
            + videoId + "?playsinline=1&amp;enablejsapi=1&amp;origin=" + origin + "'></iframe>";
        player.loadDataWithBaseURL(origin + "/", html, "text/html", "UTF-8", null);
    }

    private void openYouTube(String videoId) {
        Uri address = new Uri.Builder().scheme("https").authority("www.youtube.com")
            .path("watch").appendQueryParameter("v", videoId).build();
        try {
            startActivity(new Intent(Intent.ACTION_VIEW, address));
        } catch (android.content.ActivityNotFoundException missingBrowser) {
            Toast.makeText(this, "Thi\u1ebft b\u1ecb ch\u01b0a c\u00f3 \u1ee9ng d\u1ee5ng m\u1edf YouTube", Toast.LENGTH_SHORT).show();
        }
    }

    @Override
    protected void onPause() {
        if (player != null) {
            player.evaluateJavascript("document.getElementById('sora-player').contentWindow.postMessage("
                + "JSON.stringify({event:'command',func:'pauseVideo',args:[]}), 'https://www.youtube.com')", null);
            player.onPause();
        }
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (player != null) {
            player.onResume();
        }
    }

    @Override
    protected void onDestroy() {
        if (player != null) {
            ((ViewGroup) player.getParent()).removeView(player);
            player.destroy();
            player = null;
        }
        super.onDestroy();
    }
}
