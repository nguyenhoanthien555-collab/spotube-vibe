package app.soravibe.mobile;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.graphics.drawable.Icon;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;

public final class SoraPlaybackService extends Service {
    private static final String CHANNEL_ID = "sora_playback";
    private static final int NOTIF_ID = 4101;
    private static final long WAKE_LOCK_TIMEOUT_MS = 4L * 60L * 60L * 1000L;

    public static final String ACTION_UPDATE = "app.soravibe.mobile.action.UPDATE";
    public static final String ACTION_TOGGLE = "app.soravibe.mobile.action.TOGGLE";
    public static final String ACTION_NEXT = "app.soravibe.mobile.action.NEXT";
    public static final String ACTION_PREV = "app.soravibe.mobile.action.PREV";
    public static final String ACTION_STOP = "app.soravibe.mobile.action.STOP";

    public static final int CMD_TOGGLE = 1;
    public static final int CMD_NEXT = 2;
    public static final int CMD_PREV = 3;
    public static final int CMD_PAUSE = 4;
    public static final int CMD_PLAY = 5;

    static {
        System.loadLibrary("sora_mobile");
    }

    private static native void onRemoteCommand(int action);

    private static volatile SoraPlaybackService instance;
    private static volatile String currentTitle = "Sora";
    private static volatile String currentArtist = "\u0110ang ph\u00e1t nh\u1ea1c";
    private static volatile boolean currentPlaying;

    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private MediaSession mediaSession;
    private PowerManager.WakeLock wakeLock;
    private boolean foregroundActive;

    public static void updateMetadata(Context ctx, String title, String artist) {
        currentTitle = (title != null && !title.trim().isEmpty()) ? title.trim() : "Sora";
        currentArtist = (artist != null && !artist.trim().isEmpty())
                ? artist.trim()
                : "\u0110ang ph\u00e1t nh\u1ea1c";
        SoraPlaybackService svc = instance;
        if (svc != null) {
            svc.postRefresh(false);
        } else if (ctx != null && currentPlaying) {
            startOrUpdateService(ctx);
        }
    }

    public static void onPlaybackStateChanged(Context ctx, boolean playing) {
        currentPlaying = playing;
        SoraPlaybackService svc = instance;
        if (svc != null) {
            svc.postRefresh(true);
        } else if (ctx != null && playing) {
            startOrUpdateService(ctx);
        }
    }

    public static void stopService(Context ctx) {
        currentPlaying = false;
        SoraPlaybackService svc = instance;
        if (svc != null) {
            svc.postStop();
        } else if (ctx != null) {
            try {
                ctx.getApplicationContext().stopService(new Intent(ctx, SoraPlaybackService.class));
            } catch (RuntimeException ignored) {
            }
        }
    }

    private static void startOrUpdateService(Context ctx) {
        try {
            Context app = ctx.getApplicationContext();
            Intent intent = new Intent(app, SoraPlaybackService.class).setAction(ACTION_UPDATE);
            app.startForegroundService(intent);
        } catch (RuntimeException ignored) {
        }
    }

    @Override
    public void onCreate() {
        super.onCreate();
        instance = this;
        ensureNotificationChannel();
        initMediaSession();
        initWakeLock();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String action = (intent != null) ? intent.getAction() : ACTION_UPDATE;
        refreshNotificationAndSession(true);
        if (ACTION_TOGGLE.equals(action)) {
            dispatchRemote(CMD_TOGGLE);
        } else if (ACTION_NEXT.equals(action)) {
            dispatchRemote(CMD_NEXT);
        } else if (ACTION_PREV.equals(action)) {
            dispatchRemote(CMD_PREV);
        } else if (ACTION_STOP.equals(action)) {
            currentPlaying = false;
            dispatchRemote(CMD_PAUSE);
            releaseWakeLock();
            stopForegroundCompat();
            stopSelf();
            return START_NOT_STICKY;
        }
        syncWakeLock();
        return START_NOT_STICKY;
    }

    @Override
    public void onTaskRemoved(Intent rootIntent) {
        if (!currentPlaying) {
            releaseWakeLock();
            stopForegroundCompat();
            stopSelf();
        }
        super.onTaskRemoved(rootIntent);
    }

    @Override
    public void onDestroy() {
        if (instance == this) {
            instance = null;
        }
        releaseWakeLock();
        if (mediaSession != null) {
            try {
                mediaSession.setActive(false);
                mediaSession.release();
            } catch (RuntimeException ignored) {
            }
            mediaSession = null;
        }
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void postRefresh(boolean ensureForeground) {
        mainHandler.post(() -> {
            refreshNotificationAndSession(ensureForeground);
            syncWakeLock();
        });
    }

    private void postStop() {
        mainHandler.post(() -> {
            releaseWakeLock();
            stopForegroundCompat();
            stopSelf();
        });
    }

    private void dispatchRemote(int cmd) {
        try {
            onRemoteCommand(cmd);
        } catch (Throwable ignored) {
        }
    }

    private void ensureNotificationChannel() {
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (nm == null) {
            return;
        }
        NotificationChannel channel = new NotificationChannel(
                CHANNEL_ID,
                "Sora Playback",
                NotificationManager.IMPORTANCE_LOW
        );
        channel.setDescription("Gi\u1eef nh\u1ea1c ph\u00e1t li\u00ean t\u1ee5c khi ch\u1ea1y n\u1ec1n");
        channel.setShowBadge(false);
        channel.setSound(null, null);
        nm.createNotificationChannel(channel);
    }

    private void initMediaSession() {
        try {
            mediaSession = new MediaSession(this, "SoraPlaybackSession");
            mediaSession.setCallback(new MediaSession.Callback() {
                @Override
                public void onPlay() {
                    dispatchRemote(CMD_PLAY);
                }

                @Override
                public void onPause() {
                    dispatchRemote(CMD_PAUSE);
                }

                @Override
                public void onSkipToNext() {
                    dispatchRemote(CMD_NEXT);
                }

                @Override
                public void onSkipToPrevious() {
                    dispatchRemote(CMD_PREV);
                }

                @Override
                public void onStop() {
                    currentPlaying = false;
                    dispatchRemote(CMD_PAUSE);
                    releaseWakeLock();
                    stopForegroundCompat();
                    stopSelf();
                }
            }, mainHandler);
            mediaSession.setActive(true);
        } catch (RuntimeException ignored) {
            mediaSession = null;
        }
    }

    private void initWakeLock() {
        try {
            PowerManager pm = getSystemService(PowerManager.class);
            if (pm != null) {
                wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Sora:PlaybackWakeLock");
                wakeLock.setReferenceCounted(false);
            }
        } catch (RuntimeException ignored) {
            wakeLock = null;
        }
    }

    private void syncWakeLock() {
        PowerManager.WakeLock wl = wakeLock;
        if (wl == null) {
            return;
        }
        try {
            if (currentPlaying) {
                if (!wl.isHeld()) {
                    wl.acquire(WAKE_LOCK_TIMEOUT_MS);
                }
            } else if (wl.isHeld()) {
                wl.release();
            }
        } catch (RuntimeException ignored) {
        }
    }

    private void releaseWakeLock() {
        PowerManager.WakeLock wl = wakeLock;
        if (wl == null) {
            return;
        }
        try {
            if (wl.isHeld()) {
                wl.release();
            }
        } catch (RuntimeException ignored) {
        }
    }

    private void refreshNotificationAndSession(boolean ensureForeground) {
        updateSessionMetadataAndState();
        Notification notification = buildNotification();
        if (ensureForeground || !foregroundActive) {
            startForegroundCompat(notification);
        } else {
            NotificationManager nm = getSystemService(NotificationManager.class);
            if (nm != null) {
                try {
                    nm.notify(NOTIF_ID, notification);
                } catch (RuntimeException ignored) {
                }
            }
        }
    }

    private void updateSessionMetadataAndState() {
        MediaSession session = mediaSession;
        if (session == null) {
            return;
        }
        try {
            MediaMetadata metadata = new MediaMetadata.Builder()
                    .putString(MediaMetadata.METADATA_KEY_TITLE, currentTitle)
                    .putString(MediaMetadata.METADATA_KEY_ARTIST, currentArtist)
                    .build();
            session.setMetadata(metadata);

            long actions = PlaybackState.ACTION_PLAY
                    | PlaybackState.ACTION_PAUSE
                    | PlaybackState.ACTION_PLAY_PAUSE
                    | PlaybackState.ACTION_SKIP_TO_NEXT
                    | PlaybackState.ACTION_SKIP_TO_PREVIOUS
                    | PlaybackState.ACTION_STOP;
            int pbState = currentPlaying ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED;
            PlaybackState state = new PlaybackState.Builder()
                    .setActions(actions)
                    .setState(pbState, PlaybackState.PLAYBACK_POSITION_UNKNOWN, currentPlaying ? 1.0f : 0.0f)
                    .build();
            session.setPlaybackState(state);
        } catch (RuntimeException ignored) {
        }
    }

    private Notification buildNotification() {
        Intent contentIntent = new Intent(this, android.app.NativeActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP
                        | Intent.FLAG_ACTIVITY_CLEAR_TOP
                        | Intent.FLAG_ACTIVITY_REORDER_TO_FRONT);
        PendingIntent contentPi = PendingIntent.getActivity(
                this,
                100,
                contentIntent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
        );

        PendingIntent prevPi = servicePendingIntent(101, ACTION_PREV);
        PendingIntent togglePi = servicePendingIntent(102, ACTION_TOGGLE);
        PendingIntent nextPi = servicePendingIntent(103, ACTION_NEXT);
        PendingIntent stopPi = servicePendingIntent(104, ACTION_STOP);

        int toggleIcon = currentPlaying
                ? android.R.drawable.ic_media_pause
                : android.R.drawable.ic_media_play;
        String toggleLabel = currentPlaying ? "T\u1ea1m d\u1eebng" : "Ph\u00e1t ti\u1ebfp";

        Notification.Builder builder = new Notification.Builder(this, CHANNEL_ID)
                .setSmallIcon(currentPlaying
                        ? android.R.drawable.ic_media_play
                        : android.R.drawable.ic_media_pause)
                .setContentTitle(currentTitle)
                .setContentText(currentArtist)
                .setContentIntent(contentPi)
                .setDeleteIntent(stopPi)
                .setOngoing(currentPlaying)
                .setOnlyAlertOnce(true)
                .setShowWhen(false)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setCategory(Notification.CATEGORY_TRANSPORT)
                .addAction(new Notification.Action.Builder(
                        Icon.createWithResource(this, android.R.drawable.ic_media_previous),
                        "Tr\u01b0\u1edbc",
                        prevPi
                ).build())
                .addAction(new Notification.Action.Builder(
                        Icon.createWithResource(this, toggleIcon),
                        toggleLabel,
                        togglePi
                ).build())
                .addAction(new Notification.Action.Builder(
                        Icon.createWithResource(this, android.R.drawable.ic_media_next),
                        "Ti\u1ebfp",
                        nextPi
                ).build());

        if (mediaSession != null) {
            Notification.MediaStyle style = new Notification.MediaStyle()
                    .setMediaSession(mediaSession.getSessionToken())
                    .setShowActionsInCompactView(0, 1, 2);
            builder.setStyle(style);
        }
        return builder.build();
    }

    private PendingIntent servicePendingIntent(int requestCode, String action) {
        Intent intent = new Intent(this, SoraPlaybackService.class).setAction(action);
        return PendingIntent.getService(
                this,
                requestCode,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
        );
    }

    private void startForegroundCompat(Notification notification) {
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(NOTIF_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            } else {
                startForeground(NOTIF_ID, notification);
            }
            foregroundActive = true;
        } catch (RuntimeException ignored) {
        }
    }

    private void stopForegroundCompat() {
        foregroundActive = false;
        try {
            stopForeground(STOP_FOREGROUND_REMOVE);
        } catch (RuntimeException ignored) {
        }
    }
}
