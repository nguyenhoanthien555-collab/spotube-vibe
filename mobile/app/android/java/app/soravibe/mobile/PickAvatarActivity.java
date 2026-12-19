package app.soravibe.mobile;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Matrix;
import android.media.ExifInterface;
import android.net.Uri;
import android.os.Bundle;
import android.util.Base64;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;

/**
 * Picks an image via SAF ACTION_OPEN_DOCUMENT, applies EXIF orientation,
 * center-crops & scales to 128x128 JPEG, and sends a compact base64 data URI
 * (<= 15,500 chars) back to Rust via JNI.
 */
public final class PickAvatarActivity extends Activity {
    private static final int REQ_PICK_IMAGE = 7;
    private static final int AVATAR_SIZE = 128;
    private static final int MAX_DATA_URI_CHARS = 15_500;

    static {
        System.loadLibrary("sora_mobile");
    }

    private static native void nativeOnAvatarPicked(String dataUriOrEmpty);

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        if (savedInstanceState != null) {
            return;
        }
        Intent picker = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("image/*");
        try {
            startActivityForResult(picker, REQ_PICK_IMAGE);
        } catch (Throwable err) {
            deliver("");
            finish();
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != REQ_PICK_IMAGE) {
            return;
        }
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            deliver("");
            finish();
            return;
        }
        final Uri uri = data.getData();
        new Thread(() -> {
            String result = "";
            try {
                result = decodeAndEncodeAvatar(uri);
            } catch (Throwable ignored) {
                result = "";
            }
            deliver(result);
            runOnUiThread(this::finish);
        }, "sora-avatar-encode").start();
    }

    private void deliver(String value) {
        try {
            nativeOnAvatarPicked(value == null ? "" : value);
        } catch (Throwable ignored) {
        }
    }

    private String decodeAndEncodeAvatar(Uri uri) throws Exception {
        int rotation = 0;
        try (InputStream exifIn = getContentResolver().openInputStream(uri)) {
            if (exifIn != null) {
                ExifInterface exif = new ExifInterface(exifIn);
                int orientation = exif.getAttributeInt(
                        ExifInterface.TAG_ORIENTATION,
                        ExifInterface.ORIENTATION_NORMAL);
                if (orientation == ExifInterface.ORIENTATION_ROTATE_90) {
                    rotation = 90;
                } else if (orientation == ExifInterface.ORIENTATION_ROTATE_180) {
                    rotation = 180;
                } else if (orientation == ExifInterface.ORIENTATION_ROTATE_270) {
                    rotation = 270;
                }
            }
        } catch (Throwable ignored) {
        }

        BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        try (InputStream in = getContentResolver().openInputStream(uri)) {
            if (in != null) {
                BitmapFactory.decodeStream(in, null, bounds);
            }
        }
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) {
            return "";
        }
        int sample = 1;
        int minDim = Math.min(bounds.outWidth, bounds.outHeight);
        while (minDim / (sample * 2) >= AVATAR_SIZE * 2) {
            sample *= 2;
        }

        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inSampleSize = sample;
        Bitmap decoded;
        try (InputStream in = getContentResolver().openInputStream(uri)) {
            if (in == null) {
                return "";
            }
            decoded = BitmapFactory.decodeStream(in, null, opts);
        }
        if (decoded == null) {
            return "";
        }

        Bitmap oriented = decoded;
        if (rotation != 0) {
            Matrix m = new Matrix();
            m.postRotate(rotation);
            oriented = Bitmap.createBitmap(
                    decoded, 0, 0, decoded.getWidth(), decoded.getHeight(), m, true);
            if (oriented != decoded) {
                decoded.recycle();
            }
        }

        int side = Math.min(oriented.getWidth(), oriented.getHeight());
        int x = Math.max(0, (oriented.getWidth() - side) / 2);
        int y = Math.max(0, (oriented.getHeight() - side) / 2);
        Bitmap square = Bitmap.createBitmap(oriented, x, y, side, side);
        if (square != oriented) {
            oriented.recycle();
        }
        Bitmap scaled = Bitmap.createScaledBitmap(square, AVATAR_SIZE, AVATAR_SIZE, true);
        if (scaled != square) {
            square.recycle();
        }

        try {
            int[] qualities = {82, 68, 55, 42};
            for (int q : qualities) {
                ByteArrayOutputStream baos = new ByteArrayOutputStream();
                scaled.compress(Bitmap.CompressFormat.JPEG, q, baos);
                String dataUri = "data:image/jpeg;base64,"
                        + Base64.encodeToString(baos.toByteArray(), Base64.NO_WRAP);
                if (dataUri.length() <= MAX_DATA_URI_CHARS) {
                    return dataUri;
                }
            }
            return "";
        } finally {
            scaled.recycle();
        }
    }
}
