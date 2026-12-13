package app.soravibe.mobile;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;

public final class ImportSessionActivity extends Activity {
    private static final int PICK_SESSION = 2;
    private static final int MAX_BYTES = 128 * 1024;

    static {
        System.loadLibrary("sora_mobile");
    }

    private static native void onSessionText(String content);
    private static native void onCancelled();

    private boolean delivered;

    @Override
    protected void onCreate(Bundle savedState) {
        super.onCreate(savedState);
        if (savedState != null) {
            return;
        }
        Intent picker = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("*/*")
                .putExtra(Intent.EXTRA_MIME_TYPES, new String[]{"application/json", "text/plain", "*/*"});
        try {
            startActivityForResult(picker, PICK_SESSION);
        } catch (RuntimeException unavailable) {
            deliverCancel();
            finish();
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != PICK_SESSION) {
            return;
        }
        Uri uri = (resultCode == RESULT_OK && data != null) ? data.getData() : null;
        if (uri == null) {
            deliverCancel();
            bringSoraToFront();
            finish();
            return;
        }
        new Thread(() -> {
            String content = null;
            try (InputStream in = getContentResolver().openInputStream(uri)) {
                if (in != null) {
                    ByteArrayOutputStream out = new ByteArrayOutputStream();
                    byte[] buf = new byte[4096];
                    int read;
                    while (out.size() < MAX_BYTES && (read = in.read(buf)) > 0) {
                        int keep = Math.min(read, MAX_BYTES - out.size());
                        out.write(buf, 0, keep);
                    }
                    content = new String(out.toByteArray(), StandardCharsets.UTF_8);
                }
            } catch (Exception ignored) {
                content = null;
            }
            delivered = true;
            if (content != null && !content.isEmpty()) {
                onSessionText(content);
            } else {
                onCancelled();
            }
            bringSoraToFront();
            runOnUiThread(this::finish);
        }, "sora-session-import").start();
    }

    private void deliverCancel() {
        if (!delivered) {
            delivered = true;
            onCancelled();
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

    @Override
    protected void onDestroy() {
        deliverCancel();
        super.onDestroy();
    }
}
