package app.soravibe.mobile;

import android.app.Activity;
import android.app.NativeActivity;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;
import java.lang.ref.WeakReference;

/**
 * Custom NativeActivity host for Sora Mobile:
 * - Intercepts Android Back gesture/button and routes it to Rust/Slint NavHistory first.
 * - Exposes the live Activity reference so RECORD_AUDIO / POST_NOTIFICATIONS runtime
 *   permission prompts and the WebRTC voice WebView actually attach and prompt the user.
 */
public final class SoraMainActivity extends NativeActivity {
    public static final int REQ_POST_NOTIFICATIONS = 4101;
    public static final int REQ_RECORD_AUDIO = SoraVoiceEngine.REQ_RECORD_AUDIO;

    static {
        System.loadLibrary("sora_mobile");
    }

    private static native boolean nativeOnBackPressed();

    private static volatile WeakReference<Activity> currentActivityRef = new WeakReference<>(null);
    private OnBackInvokedCallback backCallback;

    public static Activity getCurrentActivity() {
        Activity act = currentActivityRef.get();
        if (act == null || act.isFinishing() || act.isDestroyed()) {
            return null;
        }
        return act;
    }

    public static boolean requestAudioPermission() {
        Activity act = getCurrentActivity();
        if (act == null) {
            return false;
        }
        if (act.checkSelfPermission("android.permission.RECORD_AUDIO")
                == PackageManager.PERMISSION_GRANTED) {
            return true;
        }
        act.runOnUiThread(() -> {
            try {
                act.requestPermissions(
                        new String[]{"android.permission.RECORD_AUDIO"},
                        REQ_RECORD_AUDIO);
            } catch (Throwable ignored) {
            }
        });
        return false;
    }

    public static boolean requestNotificationsPermission() {
        if (Build.VERSION.SDK_INT < 33) {
            return true;
        }
        Activity act = getCurrentActivity();
        if (act == null) {
            return false;
        }
        if (act.checkSelfPermission("android.permission.POST_NOTIFICATIONS")
                == PackageManager.PERMISSION_GRANTED) {
            return true;
        }
        act.runOnUiThread(() -> {
            try {
                act.requestPermissions(
                        new String[]{"android.permission.POST_NOTIFICATIONS"},
                        REQ_POST_NOTIFICATIONS);
            } catch (Throwable ignored) {
            }
        });
        return false;
    }

    public static void openAppSettings(Context ctx) {
        Context target = getCurrentActivity();
        if (target == null) {
            target = ctx;
        }
        if (target == null) {
            return;
        }
        try {
            Intent intent = new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS);
            intent.setData(Uri.fromParts("package", target.getPackageName(), null));
            if (!(target instanceof Activity)) {
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            }
            target.startActivity(intent);
        } catch (Throwable ignored) {
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        currentActivityRef = new WeakReference<>(this);
        super.onCreate(savedInstanceState);
        registerBackHandler();
    }

    @Override
    protected void onResume() {
        currentActivityRef = new WeakReference<>(this);
        super.onResume();
    }

    @Override
    protected void onDestroy() {
        unregisterBackHandler();
        Activity existing = currentActivityRef.get();
        if (existing == this) {
            currentActivityRef.clear();
        }
        super.onDestroy();
    }

    private void registerBackHandler() {
        if (Build.VERSION.SDK_INT >= 33) {
            try {
                if (backCallback == null) {
                    backCallback = this::dispatchBackToNative;
                }
                getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                        OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                        backCallback);
            } catch (Throwable ignored) {
            }
        }
    }

    private void unregisterBackHandler() {
        if (Build.VERSION.SDK_INT >= 33 && backCallback != null) {
            try {
                getOnBackInvokedDispatcher().unregisterOnBackInvokedCallback(backCallback);
            } catch (Throwable ignored) {
            }
            backCallback = null;
        }
    }

    private void dispatchBackToNative() {
        boolean handled = false;
        try {
            handled = nativeOnBackPressed();
        } catch (Throwable ignored) {
            handled = false;
        }
        if (!handled) {
            moveTaskToBack(true);
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        dispatchBackToNative();
    }

    @Override
    public void onRequestPermissionsResult(
            int requestCode,
            String[] permissions,
            int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode == REQ_RECORD_AUDIO) {
            boolean granted = grantResults != null
                    && grantResults.length > 0
                    && grantResults[0] == PackageManager.PERMISSION_GRANTED;
            boolean permanentlyDenied = false;
            if (!granted) {
                try {
                    permanentlyDenied = !shouldShowRequestPermissionRationale(
                            "android.permission.RECORD_AUDIO");
                } catch (Throwable ignored) {
                }
            }
            SoraVoiceEngine.onPermissionResult(granted, permanentlyDenied);
        }
    }
}
