package app.soravibe.mobile;

import android.app.Activity;
import android.content.ClipData;
import android.content.ContentResolver;
import android.content.Intent;
import android.database.Cursor;
import android.media.MediaMetadataRetriever;
import android.net.Uri;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.util.LinkedHashSet;
import java.util.Set;

public final class ImportAudioActivity extends Activity {
    private static final int OPEN_AUDIO = 1;

    static {
        System.loadLibrary("sora_mobile");
    }

    private static native void receive(int descriptor, String name, String mime,
            String title, String artist, String album, long milliseconds, long bytes);
    private static native void complete();

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        if (state != null) return;
        Intent picker = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("audio/*")
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
        try {
            startActivityForResult(picker, OPEN_AUDIO);
        } catch (RuntimeException unavailable) {
            unreadable();
            complete();
            finish();
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != OPEN_AUDIO) return;
        if (resultCode != RESULT_OK || data == null) {
            complete();
            finish();
            return;
        }
        Set<Uri> documents = new LinkedHashSet<>();
        ClipData clip = data.getClipData();
        if (clip != null) {
            for (int index = 0; index < clip.getItemCount(); index++) {
                documents.add(clip.getItemAt(index).getUri());
            }
        } else {
            documents.add(data.getData());
        }
        new Thread(() -> {
            try {
                for (Uri document : documents) importDocument(document);
            } finally {
                complete();
                runOnUiThread(this::finish);
            }
        }, "sora-audio-intake").start();
    }

    private void importDocument(Uri uri) {
        if (uri == null || !ContentResolver.SCHEME_CONTENT.equals(uri.getScheme())) {
            unreadable();
            return;
        }
        ContentResolver resolver = getContentResolver();
        String name = uri.getLastPathSegment();
        String[] columns = {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        long bytes = -1;
        try (Cursor row = resolver.query(uri, columns, null, null, null)) {
            if (row != null && row.moveToFirst()) {
                int nameColumn = row.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                int sizeColumn = row.getColumnIndex(OpenableColumns.SIZE);
                if (nameColumn >= 0 && !row.isNull(nameColumn)) name = row.getString(nameColumn);
                if (sizeColumn >= 0 && !row.isNull(sizeColumn)) bytes = row.getLong(sizeColumn);
            }
        } catch (RuntimeException ignored) {
            // Some providers only expose the audio stream.
        }
        MediaMetadataRetriever metadata = new MediaMetadataRetriever();
        try (ParcelFileDescriptor descriptor = resolver.openFileDescriptor(uri, "r")) {
            if (descriptor == null) {
                unreadable();
                return;
            }
            metadata.setDataSource(this, uri);
            if (!"yes".equalsIgnoreCase(metadata.extractMetadata(MediaMetadataRetriever.METADATA_KEY_HAS_AUDIO))) {
                unreadable();
                return;
            }
            String title = metadata.extractMetadata(MediaMetadataRetriever.METADATA_KEY_TITLE);
            String artist = metadata.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ARTIST);
            String album = metadata.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ALBUM);
            String duration = metadata.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION);
            long milliseconds = duration == null ? 0 : Long.parseLong(duration);
            String mime = resolver.getType(uri);
            receive(descriptor.detachFd(), name, mime, title, artist, album, milliseconds, bytes);
        } catch (Exception unreadable) {
            unreadable();
        } finally {
            try {
                metadata.release();
            } catch (Exception ignored) {
                // No metadata handle remains in the app.
            }
        }
    }

    private static void unreadable() {
        receive(-1, null, null, null, null, null, 0, 0);
    }
}
