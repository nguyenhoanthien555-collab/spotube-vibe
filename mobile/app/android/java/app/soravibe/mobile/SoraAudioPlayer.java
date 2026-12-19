package app.soravibe.mobile;

import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.MediaPlayer;
import android.media.PlaybackParams;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.PowerManager;
import android.os.SystemClock;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

public final class SoraAudioPlayer {
    public static final int STATE_IDLE = 0;
    public static final int STATE_PREPARING = 1;
    public static final int STATE_PLAYING = 2;
    public static final int STATE_PAUSED = 3;
    public static final int STATE_COMPLETED = 4;
    public static final int STATE_ERROR = 5;
    public static final int STATE_RELEASED = 6;

    private static final long PREPARE_TIMEOUT_MS = 18_000L;
    private static final long STALL_SEEK_GRACE_MS = 2_000L;

    static {
        System.loadLibrary("sora_mobile");
    }

    private static native void onNativePlaybackWake();

    private static final Object LOOPER_LOCK = new Object();
    private static Handler mpHandler;
    private static volatile boolean notifPrompted;

    // Standby pre-prepared MediaPlayer pool for instant gapless track transitions
    private static final Object STANDBY_LOCK = new Object();
    private static MediaPlayer standbyMp;
    private static String standbyUrl = "";
    private static boolean standbyPrepared;
    private static int standbyDurationMs;

    public static void prepareNext(Context ctx, String url, String userAgent) {
        if (ctx == null || url == null || url.isEmpty()) {
            return;
        }
        final Context appCtx = ctx.getApplicationContext();
        synchronized (STANDBY_LOCK) {
            if (url.equals(standbyUrl) && standbyMp != null) {
                return;
            }
            MediaPlayer old = standbyMp;
            standbyMp = null;
            standbyUrl = url;
            standbyPrepared = false;
            standbyDurationMs = 0;
            if (old != null) {
                getMpHandler().post(() -> safeReleasePlayer(old));
            }
        }
        getMpHandler().post(() -> {
            MediaPlayer created = null;
            try {
                created = new MediaPlayer();
                created.setAudioAttributes(new AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                        .build());
                created.setWakeMode(appCtx, PowerManager.PARTIAL_WAKE_LOCK);
                final MediaPlayer candidate = created;
                candidate.setOnPreparedListener(p -> {
                    synchronized (STANDBY_LOCK) {
                        if (standbyMp == p && url.equals(standbyUrl)) {
                            standbyPrepared = true;
                            try {
                                int dur = p.getDuration();
                                standbyDurationMs = Math.max(0, dur);
                            } catch (RuntimeException ignored) {
                            }
                        } else {
                            safeReleasePlayer(p);
                        }
                    }
                });
                candidate.setOnErrorListener((p, what, extra) -> {
                    synchronized (STANDBY_LOCK) {
                        if (standbyMp == p) {
                            standbyMp = null;
                            standbyUrl = "";
                            standbyPrepared = false;
                            standbyDurationMs = 0;
                        }
                    }
                    safeReleasePlayer(p);
                    return true;
                });
                if (userAgent != null && !userAgent.isEmpty()
                        && (url.startsWith("http://") || url.startsWith("https://"))) {
                    Map<String, String> headers = new HashMap<>();
                    headers.put("User-Agent", userAgent);
                    try {
                        candidate.setDataSource(appCtx, Uri.parse(url), headers);
                    } catch (Throwable fallback) {
                        candidate.setDataSource(url);
                    }
                } else {
                    candidate.setDataSource(url);
                }
                synchronized (STANDBY_LOCK) {
                    if (!url.equals(standbyUrl)) {
                        safeReleasePlayer(candidate);
                        return;
                    }
                    standbyMp = candidate;
                }
                candidate.prepareAsync();
            } catch (Throwable ignored) {
                safeReleasePlayer(created);
                synchronized (STANDBY_LOCK) {
                    if (url.equals(standbyUrl)) {
                        standbyMp = null;
                        standbyUrl = "";
                        standbyPrepared = false;
                        standbyDurationMs = 0;
                    }
                }
            }
        });
    }

    public static void clearStandby() {
        MediaPlayer old;
        synchronized (STANDBY_LOCK) {
            old = standbyMp;
            standbyMp = null;
            standbyUrl = "";
            standbyPrepared = false;
            standbyDurationMs = 0;
        }
        if (old != null) {
            getMpHandler().post(() -> safeReleasePlayer(old));
        }
    }

    private static Handler getMpHandler() {
        synchronized (LOOPER_LOCK) {
            if (mpHandler == null) {
                HandlerThread thread = new HandlerThread("sora-mp-looper");
                thread.start();
                mpHandler = new Handler(thread.getLooper());
            }
            return mpHandler;
        }
    }

    private final Object lock = new Object();
    private final Context appCtx;
    private final AudioManager audioManager;
    private MediaPlayer mp;
    private AudioFocusRequest focusRequest;
    private BroadcastReceiver noisyReceiver;
    private boolean noisyRegistered;

    private int state = STATE_IDLE;
    private boolean wantPlaying = true;
    private boolean released;
    private boolean ducked;
    private boolean resumeOnFocusGain;

    private float volume;
    private float speed;
    private int pendingSeekMs;
    private int lastPositionMs;
    private int durationMs;
    private long prepareStartedAt;
    private long preparedAt;
    private int silentPolls;
    private String lastError = "";

    private final AudioManager.OnAudioFocusChangeListener focusListener;

    private SoraAudioPlayer(Context ctx, float volume, float speed, int startAtMs) {
        this.appCtx = ctx.getApplicationContext();
        this.audioManager = (AudioManager) this.appCtx.getSystemService(Context.AUDIO_SERVICE);
        this.volume = clampVolume(volume);
        this.speed = (speed > 0.1f) ? speed : 1.0f;
        this.pendingSeekMs = Math.max(0, startAtMs);
        this.lastPositionMs = this.pendingSeekMs;
        this.prepareStartedAt = SystemClock.elapsedRealtime();
        this.focusListener = buildFocusListener();
    }

    private AudioManager.OnAudioFocusChangeListener buildFocusListener() {
        return focusChange -> {
            boolean wake = false;
            synchronized (lock) {
                if (released || mp == null) {
                    return;
                }
                switch (focusChange) {
                    case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK:
                        ducked = true;
                        applyVolumeLocked();
                        break;
                    case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT:
                        if (state == STATE_PLAYING) {
                            pausePlayerSafeLocked();
                            state = STATE_PAUSED;
                            wantPlaying = false;
                            resumeOnFocusGain = true;
                            SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
                            wake = true;
                        }
                        break;
                    case AudioManager.AUDIOFOCUS_LOSS:
                        resumeOnFocusGain = false;
                        if (state == STATE_PLAYING) {
                            pausePlayerSafeLocked();
                            state = STATE_PAUSED;
                            wantPlaying = false;
                            SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
                            wake = true;
                        }
                        break;
                    case AudioManager.AUDIOFOCUS_GAIN:
                        ducked = false;
                        applyVolumeLocked();
                        if (resumeOnFocusGain && state == STATE_PAUSED) {
                            resumeOnFocusGain = false;
                            try {
                                mp.start();
                                state = STATE_PLAYING;
                                wantPlaying = true;
                                silentPolls = 0;
                                SoraPlaybackService.onPlaybackStateChanged(appCtx, true);
                                wake = true;
                            } catch (RuntimeException err) {
                                lastError = err.toString();
                                state = STATE_ERROR;
                                wantPlaying = false;
                                SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
                                wake = true;
                            }
                        }
                        break;
                    default:
                        break;
                }
            }
            if (wake) {
                wakeNative();
            }
        };
    }

    public static SoraAudioPlayer create(
            Context ctx,
            String url,
            String userAgent,
            float volume,
            float speed,
            int startAtMs
    ) {
        maybeRequestNotifications(ctx);
        SoraAudioPlayer wrapper = new SoraAudioPlayer(ctx, volume, speed, startAtMs);
        SoraPlaybackService.onPlaybackStateChanged(wrapper.appCtx, true);
        wrapper.registerNoisyReceiver();
        if (startAtMs == 0 && wrapper.tryAdoptStandby(url)) {
            return wrapper;
        }
        wrapper.startPrepareAsync(url, userAgent);
        return wrapper;
    }

    private boolean tryAdoptStandby(String url) {
        MediaPlayer adopted = null;
        int dur = 0;
        synchronized (STANDBY_LOCK) {
            if (url != null && url.equals(standbyUrl) && standbyPrepared && standbyMp != null) {
                adopted = standbyMp;
                dur = standbyDurationMs;
                standbyMp = null;
                standbyUrl = "";
                standbyPrepared = false;
                standbyDurationMs = 0;
            }
        }
        if (adopted == null) {
            return false;
        }
        final MediaPlayer activeMp = adopted;
        activeMp.setOnPreparedListener(null);
        activeMp.setOnErrorListener((player, what, extra) -> onError(player, what, extra));
        activeMp.setOnCompletionListener(player -> onCompletion(player));
        synchronized (lock) {
            this.mp = activeMp;
            if (dur > 0) {
                this.durationMs = dur;
            }
            applyVolumeLocked();
            applySpeedSafeLocked();
            preparedAt = SystemClock.elapsedRealtime();
            requestFocusLocked();
            try {
                activeMp.start();
                state = STATE_PLAYING;
                silentPolls = 0;
                SoraPlaybackService.onPlaybackStateChanged(appCtx, true);
            } catch (RuntimeException err) {
                safeReleasePlayer(activeMp);
                this.mp = null;
                return false;
            }
        }
        wakeNative();
        return true;
    }

    private static void maybeRequestNotifications(Context ctx) {
        if (notifPrompted || Build.VERSION.SDK_INT < 33) {
            return;
        }
        Activity act = (ctx instanceof Activity)
                ? (Activity) ctx
                : SoraMainActivity.getCurrentActivity();
        if (act == null || act.isFinishing() || act.isDestroyed()) {
            return;
        }
        notifPrompted = true;
        try {
            if (act.checkSelfPermission("android.permission.POST_NOTIFICATIONS")
                    != android.content.pm.PackageManager.PERMISSION_GRANTED) {
                act.runOnUiThread(() -> {
                    try {
                        act.requestPermissions(
                                new String[]{"android.permission.POST_NOTIFICATIONS"},
                                SoraMainActivity.REQ_POST_NOTIFICATIONS);
                    } catch (RuntimeException ignored) {
                    }
                });
            }
        } catch (RuntimeException ignored) {
        }
    }

    private void startPrepareAsync(String url, String userAgent) {
        CountDownLatch latch = new CountDownLatch(1);
        getMpHandler().post(() -> {
            MediaPlayer created = null;
            try {
                created = new MediaPlayer();
                created.setAudioAttributes(new AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                        .build());
                created.setWakeMode(appCtx, PowerManager.PARTIAL_WAKE_LOCK);

                final MediaPlayer activeMp = created;
                activeMp.setOnPreparedListener(player -> onPrepared(player));
                activeMp.setOnErrorListener((player, what, extra) -> onError(player, what, extra));
                activeMp.setOnCompletionListener(player -> onCompletion(player));

                if (userAgent != null && !userAgent.isEmpty()
                        && (url.startsWith("http://") || url.startsWith("https://"))) {
                    Map<String, String> headers = new HashMap<>();
                    headers.put("User-Agent", userAgent);
                    try {
                        activeMp.setDataSource(appCtx, Uri.parse(url), headers);
                    } catch (Throwable fallback) {
                        activeMp.setDataSource(url);
                    }
                } else {
                    activeMp.setDataSource(url);
                }

                synchronized (lock) {
                    if (released) {
                        safeReleasePlayer(activeMp);
                        return;
                    }
                    this.mp = activeMp;
                    this.state = STATE_PREPARING;
                    this.prepareStartedAt = SystemClock.elapsedRealtime();
                    this.silentPolls = 0;
                }
                activeMp.prepareAsync();
            } catch (Throwable err) {
                safeReleasePlayer(created);
                synchronized (lock) {
                    if (!released) {
                        this.mp = null;
                        this.state = STATE_ERROR;
                        this.wantPlaying = false;
                        this.lastError = err.toString();
                    }
                }
                wakeNative();
            } finally {
                latch.countDown();
            }
        });
        try {
            latch.await(3, TimeUnit.SECONDS);
        } catch (InterruptedException ignored) {
            Thread.currentThread().interrupt();
        }
    }

    private void onPrepared(MediaPlayer player) {
        boolean shouldWake = false;
        synchronized (lock) {
            if (released || player != this.mp || state == STATE_RELEASED || state == STATE_ERROR) {
                return;
            }
            applyVolumeLocked();
            try {
                int dur = player.getDuration();
                if (dur > 0) {
                    durationMs = dur;
                }
            } catch (RuntimeException ignored) {
            }
            if (pendingSeekMs > 0) {
                int targetSeek = pendingSeekMs;
                if (durationMs > 5_000 && targetSeek > durationMs - 2_000) {
                    targetSeek = durationMs - 2_000;
                }
                try {
                    if (Build.VERSION.SDK_INT >= 26) {
                        player.seekTo(targetSeek, MediaPlayer.SEEK_CLOSEST);
                    } else {
                        player.seekTo(targetSeek);
                    }
                    lastPositionMs = targetSeek;
                } catch (RuntimeException ignored) {
                }
            }
            applySpeedSafeLocked();
            preparedAt = SystemClock.elapsedRealtime();
            if (wantPlaying) {
                requestFocusLocked();
                try {
                    player.start();
                    state = STATE_PLAYING;
                    silentPolls = 0;
                    SoraPlaybackService.onPlaybackStateChanged(appCtx, true);
                } catch (RuntimeException err) {
                    lastError = err.toString();
                    state = STATE_ERROR;
                    wantPlaying = false;
                    SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
                }
            } else {
                state = STATE_PAUSED;
                SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
            }
            shouldWake = true;
        }
        if (shouldWake) {
            wakeNative();
        }
    }

    private boolean onError(MediaPlayer player, int what, int extra) {
        synchronized (lock) {
            if (released || player != this.mp) {
                return true;
            }
            if (extra == MediaPlayer.MEDIA_ERROR_IO || extra == -1004) {
                lastError = "MediaPlayer error (" + what + ", -1004): Loi doc luong am thanh";
            } else {
                lastError = "MediaPlayer error (" + what + ", " + extra + ")";
            }
            state = STATE_ERROR;
            wantPlaying = false;
            resumeOnFocusGain = false;
            SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
        }
        wakeNative();
        return true;
    }

    private void onCompletion(MediaPlayer player) {
        synchronized (lock) {
            if (released || player != this.mp || state == STATE_ERROR || state == STATE_RELEASED) {
                return;
            }
            try {
                int pos = player.getCurrentPosition();
                if (pos > 0) {
                    lastPositionMs = pos;
                }
                int dur = player.getDuration();
                if (dur > 0) {
                    durationMs = dur;
                }
            } catch (RuntimeException ignored) {
            }
            state = STATE_COMPLETED;
            wantPlaying = false;
            resumeOnFocusGain = false;
        }
        wakeNative();
    }

    public int toggle() {
        synchronized (lock) {
            if (released || mp == null) {
                return -1;
            }
            if (state == STATE_PLAYING) {
                resumeOnFocusGain = false;
                wantPlaying = false;
                pausePlayerSafeLocked();
                state = STATE_PAUSED;
                SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
                return 0;
            }
            if (state == STATE_PREPARING) {
                if (SystemClock.elapsedRealtime() - prepareStartedAt > 12_000L) {
                    lastError = "H\u1ebft th\u1eddi gian ch\u1edd lu\u1ed3ng ph\u00e1t";
                    state = STATE_ERROR;
                    return -1;
                }
                wantPlaying = !wantPlaying;
                SoraPlaybackService.onPlaybackStateChanged(appCtx, wantPlaying);
                return wantPlaying ? 1 : 0;
            }
            if (state == STATE_PAUSED || state == STATE_COMPLETED) {
                requestFocusLocked();
                try {
                    if (state == STATE_COMPLETED) {
                        mp.seekTo(0);
                        lastPositionMs = 0;
                    }
                    mp.start();
                    if (!mp.isPlaying()) {
                        lastError = "Tr\u00ecnh ph\u00e1t kh\u00f4ng th\u1ec3 ti\u1ebfp t\u1ee5c ph\u00e1t";
                        state = STATE_ERROR;
                        wantPlaying = false;
                        return -1;
                    }
                    state = STATE_PLAYING;
                    wantPlaying = true;
                    resumeOnFocusGain = false;
                    silentPolls = 0;
                    SoraPlaybackService.onPlaybackStateChanged(appCtx, true);
                    return 1;
                } catch (RuntimeException err) {
                    lastError = err.toString();
                    state = STATE_ERROR;
                    wantPlaying = false;
                    return -1;
                }
            }
            return -1;
        }
    }

    public void pause() {
        synchronized (lock) {
            resumeOnFocusGain = false;
            wantPlaying = false;
            if (released || mp == null) {
                return;
            }
            if (state == STATE_PLAYING) {
                pausePlayerSafeLocked();
                state = STATE_PAUSED;
            }
            SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
        }
    }

    public void seekTo(int ms) {
        int clamped = Math.max(0, ms);
        synchronized (lock) {
            if (released || mp == null) {
                return;
            }
            if (state == STATE_PREPARING) {
                pendingSeekMs = clamped;
                lastPositionMs = clamped;
                return;
            }
            if (state == STATE_PLAYING || state == STATE_PAUSED || state == STATE_COMPLETED) {
                try {
                    if (Build.VERSION.SDK_INT >= 26) {
                        mp.seekTo(clamped, MediaPlayer.SEEK_CLOSEST);
                    } else {
                        mp.seekTo(clamped);
                    }
                    pendingSeekMs = clamped;
                    lastPositionMs = clamped;
                    preparedAt = SystemClock.elapsedRealtime();
                } catch (RuntimeException ignored) {
                }
            }
        }
    }

    public void setVolume(float newVolume) {
        synchronized (lock) {
            this.volume = clampVolume(newVolume);
            applyVolumeLocked();
        }
    }

    public void setSpeed(float newSpeed) {
        synchronized (lock) {
            this.speed = (newSpeed > 0.1f) ? newSpeed : 1.0f;
            applySpeedSafeLocked();
        }
    }

    public int getAudioSessionId() {
        synchronized (lock) {
            if (released || mp == null || state == STATE_IDLE || state == STATE_ERROR || state == STATE_RELEASED) {
                return 0;
            }
            try {
                return Math.max(0, mp.getAudioSessionId());
            } catch (RuntimeException ignored) {
                return 0;
            }
        }
    }

    public String getLastError() {
        synchronized (lock) {
            return (lastError != null) ? lastError : "";
        }
    }

    public int[] pollSnapshot() {
        boolean wake = false;
        int[] out;
        synchronized (lock) {
            long now = SystemClock.elapsedRealtime();
            if (state == STATE_PREPARING && (now - prepareStartedAt) > PREPARE_TIMEOUT_MS) {
                lastError = "H\u1ebft th\u1eddi gian ch\u1edd t\u1ea3i lu\u1ed3ng ph\u00e1t";
                state = STATE_ERROR;
                wantPlaying = false;
                SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
                wake = true;
            } else if (mp != null && (state == STATE_PLAYING || state == STATE_PAUSED)) {
                try {
                    int pos = mp.getCurrentPosition();
                    int dur = mp.getDuration();
                    if (dur > 0) {
                        durationMs = dur;
                    }
                    if (pos > 0 || (now - preparedAt) > STALL_SEEK_GRACE_MS) {
                        if (pos >= 0) {
                            lastPositionMs = pos;
                        }
                    }
                    if (state == STATE_PLAYING) {
                        boolean alive = mp.isPlaying();
                        if (!alive) {
                            silentPolls++;
                            if (silentPolls >= 4) {
                                lastError = "Tr\u00ecnh ph\u00e1t b\u1ecb ng\u1eaft \u0111\u1ed9t ng\u1ed9t";
                                state = STATE_ERROR;
                                wantPlaying = false;
                                SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
                                wake = true;
                            }
                        } else {
                            silentPolls = 0;
                        }
                    }
                } catch (RuntimeException err) {
                    lastError = err.toString();
                    state = STATE_ERROR;
                    wantPlaying = false;
                    SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
                    wake = true;
                }
            }
            out = new int[]{state, Math.max(0, lastPositionMs), Math.max(0, durationMs)};
        }
        if (wake) {
            wakeNative();
        }
        return out;
    }

    public void release() {
        MediaPlayer toRelease;
        synchronized (lock) {
            released = true;
            state = STATE_RELEASED;
            wantPlaying = false;
            resumeOnFocusGain = false;
            toRelease = mp;
            mp = null;
        }
        unregisterNoisyReceiver();
        abandonFocus();
        if (toRelease != null) {
            getMpHandler().post(() -> safeReleasePlayer(toRelease));
        }
    }

    private void registerNoisyReceiver() {
        if (noisyRegistered) {
            return;
        }
        noisyReceiver = new BroadcastReceiver() {
            @Override
            public void onReceive(Context context, Intent intent) {
                if (intent == null || !AudioManager.ACTION_AUDIO_BECOMING_NOISY.equals(intent.getAction())) {
                    return;
                }
                boolean shouldWake = false;
                synchronized (lock) {
                    if (!released && (wantPlaying || state == STATE_PLAYING)) {
                        resumeOnFocusGain = false;
                        wantPlaying = false;
                        if (state == STATE_PLAYING && mp != null) {
                            pausePlayerSafeLocked();
                            state = STATE_PAUSED;
                        }
                        SoraPlaybackService.onPlaybackStateChanged(appCtx, false);
                        shouldWake = true;
                    }
                }
                if (shouldWake) {
                    wakeNative();
                }
            }
        };
        try {
            IntentFilter filter = new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY);
            if (Build.VERSION.SDK_INT >= 33) {
                appCtx.registerReceiver(noisyReceiver, filter, Context.RECEIVER_NOT_EXPORTED);
            } else {
                appCtx.registerReceiver(noisyReceiver, filter);
            }
            noisyRegistered = true;
        } catch (RuntimeException ignored) {
            noisyReceiver = null;
        }
    }

    private void unregisterNoisyReceiver() {
        if (!noisyRegistered || noisyReceiver == null) {
            return;
        }
        try {
            appCtx.unregisterReceiver(noisyReceiver);
        } catch (RuntimeException ignored) {
        }
        noisyRegistered = false;
        noisyReceiver = null;
    }

    private void requestFocusLocked() {
        if (audioManager == null) {
            return;
        }
        try {
            if (focusRequest == null) {
                AudioAttributes attrs = new AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                        .build();
                focusRequest = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                        .setAudioAttributes(attrs)
                        .setAcceptsDelayedFocusGain(true)
                        .setWillPauseWhenDucked(false)
                        .setOnAudioFocusChangeListener(focusListener, getMpHandler())
                        .build();
            }
            audioManager.requestAudioFocus(focusRequest);
        } catch (RuntimeException ignored) {
        }
    }

    private void abandonFocus() {
        if (audioManager == null || focusRequest == null) {
            return;
        }
        try {
            audioManager.abandonAudioFocusRequest(focusRequest);
        } catch (RuntimeException ignored) {
        }
    }

    private void applyVolumeLocked() {
        if (mp == null || state == STATE_IDLE || state == STATE_ERROR || state == STATE_RELEASED) {
            return;
        }
        float effective = ducked ? (volume * 0.25f) : volume;
        try {
            mp.setVolume(effective, effective);
        } catch (RuntimeException ignored) {
        }
    }

    private void applySpeedSafeLocked() {
        if (mp == null || (state != STATE_PLAYING && state != STATE_PAUSED)) {
            return;
        }
        try {
            boolean wasPlaying = mp.isPlaying();
            PlaybackParams params = mp.getPlaybackParams();
            params.setSpeed(speed);
            mp.setPlaybackParams(params);
            if (!wasPlaying) {
                mp.pause();
            }
        } catch (RuntimeException ignored) {
        }
    }

    private void pausePlayerSafeLocked() {
        if (mp == null) {
            return;
        }
        try {
            if (mp.isPlaying()) {
                mp.pause();
            }
        } catch (RuntimeException ignored) {
        }
    }

    private static void safeReleasePlayer(MediaPlayer player) {
        if (player == null) {
            return;
        }
        try {
            player.setOnPreparedListener(null);
            player.setOnErrorListener(null);
            player.setOnCompletionListener(null);
        } catch (RuntimeException ignored) {
        }
        try {
            player.release();
        } catch (RuntimeException ignored) {
        }
    }

    private static float clampVolume(float v) {
        if (Float.isNaN(v)) {
            return 1.0f;
        }
        return Math.max(0.0f, Math.min(1.0f, v));
    }

    private static void wakeNative() {
        try {
            onNativePlaybackWake();
        } catch (Throwable ignored) {
        }
    }
}
