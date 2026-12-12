package app.soravibe.mobile;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;

public final class GoogleReturnActivity extends Activity {
    static {
        System.loadLibrary("sora_mobile");
    }

    private static native void receive(String url);

    @Override
    protected void onCreate(Bundle savedState) {
        super.onCreate(savedState);
        Uri url = getIntent().getData();
        if (url != null && Intent.ACTION_VIEW.equals(getIntent().getAction())
                && "app.soravibe.mobile".equals(url.getScheme())
                && "google".equals(url.getHost()) && "/return".equals(url.getPath())) {
            receive(url.toString());
            Intent sora = new Intent(this, android.app.NativeActivity.class)
                    .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            startActivity(sora);
        }
        finish();
    }
}
