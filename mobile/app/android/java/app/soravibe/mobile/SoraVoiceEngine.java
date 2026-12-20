package app.soravibe.mobile;

import android.app.Activity;
import android.content.Context;
import android.content.pm.PackageManager;
import android.media.AudioDeviceInfo;
import android.media.AudioManager;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.view.ViewGroup;
import android.webkit.CookieManager;
import android.webkit.JavascriptInterface;
import android.webkit.PermissionRequest;
import android.webkit.WebChromeClient;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import org.json.JSONObject;
import java.lang.ref.WeakReference;

/**
 * Headless 1x1 transparent WebView hosting a WebRTC Opus audio mesh + VAD
 * with identical STUN/Complete-ICE/offerer tie-break signaling as Sora PC.
 */
public final class SoraVoiceEngine {
    public static final int REQ_RECORD_AUDIO = 4102;
    private static final String BASE_ORIGIN = "https://sora-voice.local/";

    static {
        System.loadLibrary("sora_mobile");
    }

    private static native void onNativeSignal(String toUid, String sessionId, String kind, String sdp);
    private static native void onNativeVoiceState(
            boolean active,
            boolean speaking,
            boolean remoteSpeaking,
            String statusMsg);

    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static Context appCtx;
    private static WeakReference<Activity> activityRef = new WeakReference<>(null);
    private static WebView webView;
    private static boolean pageReady;
    private static String pendingJoinCall;
    private static boolean audioRouted;

    private static final String VOICE_HTML =
            "<!doctype html><html><head><meta charset='utf-8'></head><body><script>\n"
                    + "(() => {\n"
                    + "  const ICE_SERVERS = [\n"
                    + "    { urls: ['stun:stun.l.google.com:19302', 'stun:stun1.l.google.com:19302', 'stun:stun2.l.google.com:19302'] },\n"
                    + "    { urls: ['stun:stun.cloudflare.com:3478'] }\n"
                    + "  ];\n"
                    + "  const ICE_GATHER_WAIT_MS = 1500;\n"
                    + "  const VAD_TICK_MS = 120;\n"
                    + "  const VAD_THRESHOLD = 14;\n"
                    + "  function waitIceComplete(pc) {\n"
                    + "    if (!pc || pc.iceGatheringState === 'complete') return Promise.resolve();\n"
                    + "    return new Promise((resolve) => {\n"
                    + "      let done = false;\n"
                    + "      const finish = () => {\n"
                    + "        if (done) return; done = true;\n"
                    + "        clearTimeout(t);\n"
                    + "        pc.removeEventListener('icegatheringstatechange', onSt);\n"
                    + "        pc.removeEventListener('icecandidate', onIc);\n"
                    + "        resolve();\n"
                    + "      };\n"
                    + "      const onSt = () => { if (pc.iceGatheringState === 'complete') finish(); };\n"
                    + "      const onIc = (ev) => { if (!ev.candidate) finish(); };\n"
                    + "      const t = setTimeout(finish, ICE_GATHER_WAIT_MS);\n"
                    + "      pc.addEventListener('icegatheringstatechange', onSt);\n"
                    + "      pc.addEventListener('icecandidate', onIc);\n"
                    + "    });\n"
                    + "  }\n"
                    + "  function avgLevel(an, buf) {\n"
                    + "    if (!an || !buf) return 0;\n"
                    + "    try {\n"
                    + "      an.getByteFrequencyData(buf);\n"
                    + "      let s = 0; const n = Math.min(buf.length, 32);\n"
                    + "      for (let i = 0; i < n; i++) s += buf[i];\n"
                    + "      return n ? s / n : 0;\n"
                    + "    } catch { return 0; }\n"
                    + "  }\n"
                    + "  const st = {\n"
                    + "    active: false, myUid: '', sessionId: '', muted: false, deafened: false, vol: 1.0,\n"
                    + "    localStream: null, ctx: null, localAn: null, localBuf: null, localSrc: null,\n"
                    + "    peers: new Map(), vadTimer: null, lastKey: ''\n"
                    + "  };\n"
                    + "  function emitState(statusMsg) {\n"
                    + "    try { SoraAndroidVoice.emitState(st.active, !!st._sp, !!st._rsp, statusMsg || ''); } catch {}\n"
                    + "  }\n"
                    + "  function ensureCtx() {\n"
                    + "    const AC = window.AudioContext || window.webkitAudioContext;\n"
                    + "    if (!AC) return null;\n"
                    + "    if (!st.ctx) st.ctx = new AC();\n"
                    + "    if (st.ctx.state === 'suspended') st.ctx.resume().catch(() => {});\n"
                    + "    return st.ctx;\n"
                    + "  }\n"
                    + "  function applyOutputVol() {\n"
                    + "    st.peers.forEach((p) => {\n"
                    + "      if (p.gain) p.gain.gain.value = st.deafened ? 0 : st.vol;\n"
                    + "      if (p.audio) { p.audio.muted = st.deafened; p.audio.volume = p.gain ? 0 : Math.min(1, st.vol); }\n"
                    + "    });\n"
                    + "  }\n"
                    + "  function closePeer(uid) {\n"
                    + "    const p = st.peers.get(uid); if (!p) return;\n"
                    + "    st.peers.delete(uid);\n"
                    + "    try { p.pc.close(); } catch {}\n"
                    + "    try { p.src && p.src.disconnect(); } catch {}\n"
                    + "    try { p.gain && p.gain.disconnect(); } catch {}\n"
                    + "    if (p.audio) { try { p.audio.pause(); p.audio.srcObject = null; p.audio.remove(); } catch {} }\n"
                    + "  }\n"
                    + "  function createPeer(remoteUid, remoteSid) {\n"
                    + "    closePeer(remoteUid);\n"
                    + "    const pc = new RTCPeerConnection({ iceServers: ICE_SERVERS });\n"
                    + "    const entry = {\n"
                    + "      pc, remoteUid, remoteSessionId: remoteSid || '',\n"
                    + "      sentOfferKey: '', handledOfferSid: '', handledAnswerKey: '', negotiating: false,\n"
                    + "      audio: null, src: null, gain: null, an: null, buf: null\n"
                    + "    };\n"
                    + "    if (st.localStream) {\n"
                    + "      st.localStream.getAudioTracks().forEach((tr) => pc.addTrack(tr, st.localStream));\n"
                    + "    }\n"
                    + "    pc.onconnectionstatechange = () => {\n"
                    + "      if (pc.connectionState === 'failed') { entry.sentOfferKey = ''; entry.handledOfferSid = ''; }\n"
                    + "    };\n"
                    + "    pc.ontrack = (ev) => {\n"
                    + "      const stream = (ev.streams && ev.streams[0]) || new MediaStream([ev.track]);\n"
                    + "      if (!entry.audio) {\n"
                    + "        const el = document.createElement('audio');\n"
                    + "        el.autoplay = true; el.playsInline = true; el.style.display = 'none';\n"
                    + "        document.body.appendChild(el); entry.audio = el;\n"
                    + "      }\n"
                    + "      entry.audio.srcObject = stream;\n"
                    + "      const ctx = ensureCtx();\n"
                    + "      if (ctx && !entry.gain) {\n"
                    + "        try {\n"
                    + "          entry.audio.volume = 0;\n"
                    + "          const src = ctx.createMediaStreamSource(stream);\n"
                    + "          const gain = ctx.createGain();\n"
                    + "          const an = ctx.createAnalyser(); an.fftSize = 128;\n"
                    + "          gain.gain.value = st.deafened ? 0 : st.vol;\n"
                    + "          src.connect(an); an.connect(gain); gain.connect(ctx.destination);\n"
                    + "          entry.src = src; entry.gain = gain; entry.an = an; entry.buf = new Uint8Array(an.frequencyBinCount);\n"
                    + "        } catch { entry.audio.muted = st.deafened; entry.audio.volume = Math.min(1, st.vol); }\n"
                    + "      } else { entry.audio.muted = st.deafened; entry.audio.volume = Math.min(1, st.vol); }\n"
                    + "      try { entry.audio.play().catch(() => {}); } catch {}\n"
                    + "    };\n"
                    + "    st.peers.set(remoteUid, entry);\n"
                    + "    return entry;\n"
                    + "  }\n"
                    + "  function startVad() {\n"
                    + "    if (st.vadTimer) clearInterval(st.vadTimer);\n"
                    + "    st.vadTimer = setInterval(() => {\n"
                    + "      if (!st.active) return;\n"
                    + "      const localSp = !st.muted && !!st.localAn && avgLevel(st.localAn, st.localBuf) >= VAD_THRESHOLD;\n"
                    + "      let remoteSp = false;\n"
                    + "      if (!st.deafened) {\n"
                    + "        st.peers.forEach((p) => { if (p.an && avgLevel(p.an, p.buf) >= VAD_THRESHOLD) remoteSp = true; });\n"
                    + "      }\n"
                    + "      const key = `${localSp?1:0}:${remoteSp?1:0}`;\n"
                    + "      st._sp = localSp; st._rsp = remoteSp;\n"
                    + "      if (key !== st.lastKey) { st.lastKey = key; emitState(''); }\n"
                    + "    }, VAD_TICK_MS);\n"
                    + "  }\n"
                    + "  window.__soraVoiceJoin = async (myUid, sessionId, muted, deafened, vol) => {\n"
                    + "    window.__soraVoiceLeave(true);\n"
                    + "    st.active = true; st.myUid = String(myUid || ''); st.sessionId = String(sessionId || '');\n"
                    + "    st.muted = !!muted; st.deafened = !!deafened; st.vol = Math.max(0, Math.min(1.5, Number(vol) || 1));\n"
                    + "    let status = '';\n"
                    + "    try {\n"
                    + "      if (navigator.mediaDevices && navigator.mediaDevices.getUserMedia) {\n"
                    + "        st.localStream = await navigator.mediaDevices.getUserMedia({\n"
                    + "          audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true, channelCount: 1 }\n"
                    + "        });\n"
                    + "      } else { status = 'no_gum'; }\n"
                    + "    } catch (e) {\n"
                    + "      const n = (e && e.name) || '';\n"
                    + "      if (n === 'NotAllowedError' || n === 'PermissionDeniedError') {\n"
                    + "        st.active = false; emitState('denied'); return;\n"
                    + "      }\n"
                    + "      status = 'listen_only';\n"
                    + "    }\n"
                    + "    if (st.localStream) {\n"
                    + "      st.localStream.getAudioTracks().forEach((t) => { t.enabled = !st.muted; });\n"
                    + "      const ctx = ensureCtx();\n"
                    + "      if (ctx) {\n"
                    + "        try {\n"
                    + "          const src = ctx.createMediaStreamSource(st.localStream);\n"
                    + "          const an = ctx.createAnalyser(); an.fftSize = 128;\n"
                    + "          src.connect(an);\n"
                    + "          st.localSrc = src; st.localAn = an; st.localBuf = new Uint8Array(an.frequencyBinCount);\n"
                    + "        } catch {}\n"
                    + "      }\n"
                    + "    }\n"
                    + "    startVad();\n"
                    + "    emitState(status || 'connected');\n"
                    + "  };\n"
                    + "  window.__soraVoiceLeave = (silent) => {\n"
                    + "    if (st.vadTimer) { clearInterval(st.vadTimer); st.vadTimer = null; }\n"
                    + "    Array.from(st.peers.keys()).forEach(closePeer);\n"
                    + "    try { st.localSrc && st.localSrc.disconnect(); } catch {}\n"
                    + "    if (st.localStream) { st.localStream.getTracks().forEach((t) => { try { t.stop(); } catch {} }); }\n"
                    + "    st.localStream = null; st.localSrc = null; st.localAn = null; st.localBuf = null;\n"
                    + "    st.active = false; st._sp = false; st._rsp = false; st.lastKey = '';\n"
                    + "    if (!silent) emitState('left');\n"
                    + "  };\n"
                    + "  window.__soraVoiceMute = (m) => {\n"
                    + "    st.muted = !!m;\n"
                    + "    if (st.localStream) st.localStream.getAudioTracks().forEach((t) => { t.enabled = !st.muted; });\n"
                    + "    if (st.muted) { st._sp = false; emitState(''); }\n"
                    + "  };\n"
                    + "  window.__soraVoiceDeafen = (d) => {\n"
                    + "    st.deafened = !!d; applyOutputVol();\n"
                    + "  };\n"
                    + "  window.__soraVoiceVolume = (v) => {\n"
                    + "    st.vol = Math.max(0, Math.min(1.5, Number(v) || 1)); applyOutputVol();\n"
                    + "  };\n"
                    + "  window.__soraVoiceSync = async (peersJson, signalsJson) => {\n"
                    + "    if (!st.active || !st.myUid) return;\n"
                    + "    let peers = [], sigs = [];\n"
                    + "    try { peers = JSON.parse(peersJson || '[]'); } catch {}\n"
                    + "    try { sigs = JSON.parse(signalsJson || '[]'); } catch {}\n"
                    + "    const remotes = (peers || []).filter((p) => p && p.uid && p.uid !== st.myUid);\n"
                    + "    const liveSet = new Set(remotes.map((p) => p.uid));\n"
                    + "    Array.from(st.peers.keys()).forEach((uid) => { if (!liveSet.has(uid)) closePeer(uid); });\n"
                    + "    const sigByFrom = new Map();\n"
                    + "    (sigs || []).forEach((s) => { if (s && s.fromUid && s.toUid === st.myUid) sigByFrom.set(s.fromUid, s); });\n"
                    + "    for (const peer of remotes) {\n"
                    + "      const uid = peer.uid;\n"
                    + "      let entry = st.peers.get(uid);\n"
                    + "      if (!entry || (peer.sessionId && entry.remoteSessionId && entry.remoteSessionId !== peer.sessionId)) {\n"
                    + "        entry = createPeer(uid, peer.sessionId);\n"
                    + "      } else if (peer.sessionId && !entry.remoteSessionId) { entry.remoteSessionId = peer.sessionId; }\n"
                    + "      if (entry.negotiating) continue;\n"
                    + "      const isOfferer = st.myUid < uid;\n"
                    + "      const inc = sigByFrom.get(uid);\n"
                    + "      if (isOfferer) {\n"
                    + "        const offerKey = `${st.sessionId}:${peer.sessionId || ''}`;\n"
                    + "        if (entry.sentOfferKey !== offerKey) {\n"
                    + "          entry.negotiating = true;\n"
                    + "          try {\n"
                    + "            const offer = await entry.pc.createOffer({ offerToReceiveAudio: true });\n"
                    + "            await entry.pc.setLocalDescription(offer);\n"
                    + "            await waitIceComplete(entry.pc);\n"
                    + "            const sdp = (entry.pc.localDescription && entry.pc.localDescription.sdp) || offer.sdp;\n"
                    + "            SoraAndroidVoice.emitSignal(uid, st.sessionId, 'offer', sdp);\n"
                    + "            entry.sentOfferKey = offerKey;\n"
                    + "          } catch {} finally { entry.negotiating = false; }\n"
                    + "        }\n"
                    + "        if (inc && inc.kind === 'answer' && inc.sessionId === st.sessionId && entry.handledAnswerKey !== offerKey) {\n"
                    + "          try { await entry.pc.setRemoteDescription({ type: 'answer', sdp: inc.sdp }); entry.handledAnswerKey = offerKey; } catch {}\n"
                    + "        }\n"
                    + "      } else if (inc && inc.kind === 'offer' && inc.sdp && entry.handledOfferSid !== inc.sessionId) {\n"
                    + "        entry.negotiating = true;\n"
                    + "        try {\n"
                    + "          if (entry.pc.signalingState !== 'stable' && entry.pc.signalingState !== 'have-remote-offer') {\n"
                    + "            entry = createPeer(uid, peer.sessionId || inc.sessionId);\n"
                    + "          }\n"
                    + "          await entry.pc.setRemoteDescription({ type: 'offer', sdp: inc.sdp });\n"
                    + "          const ans = await entry.pc.createAnswer();\n"
                    + "          await entry.pc.setLocalDescription(ans);\n"
                    + "          await waitIceComplete(entry.pc);\n"
                    + "          const sdp = (entry.pc.localDescription && entry.pc.localDescription.sdp) || ans.sdp;\n"
                    + "          SoraAndroidVoice.emitSignal(uid, inc.sessionId, 'answer', sdp);\n"
                    + "          entry.handledOfferSid = inc.sessionId;\n"
                    + "        } catch {} finally { entry.negotiating = false; }\n"
                    + "      }\n"
                    + "    }\n"
                    + "  };\n"
                    + "  try { SoraAndroidVoice.onReady(); } catch {}\n"
                    + "})();\n"
                    + "</script></body></html>";

    private static final class Bridge {
        @JavascriptInterface
        public void onReady() {
            MAIN.post(() -> {
                pageReady = true;
                if (pendingJoinCall != null && webView != null) {
                    String js = pendingJoinCall;
                    pendingJoinCall = null;
                    webView.evaluateJavascript(js, null);
                }
            });
        }

        @JavascriptInterface
        public void emitSignal(String toUid, String sessionId, String kind, String sdp) {
            try {
                onNativeSignal(
                        toUid == null ? "" : toUid,
                        sessionId == null ? "" : sessionId,
                        kind == null ? "" : kind,
                        sdp == null ? "" : sdp);
            } catch (Throwable ignored) {
            }
        }

        @JavascriptInterface
        public void emitState(boolean active, boolean speaking, boolean remoteSpeaking, String statusMsg) {
            try {
                onNativeVoiceState(
                        active,
                        speaking,
                        remoteSpeaking,
                        statusMsg == null ? "" : statusMsg);
            } catch (Throwable ignored) {
            }
        }
    }

    private static void ensureWebViewOnUiThread() {
        if (webView != null || appCtx == null) {
            return;
        }
        Context viewCtx = activityRef.get();
        if (viewCtx == null) {
            viewCtx = appCtx;
        }
        try {
            WebView wv = new WebView(viewCtx);
            wv.setAlpha(0f);
            wv.setFocusable(false);
            wv.setFocusableInTouchMode(false);
            wv.setClickable(false);
            WebSettings settings = wv.getSettings();
            settings.setJavaScriptEnabled(true);
            settings.setDomStorageEnabled(true);
            settings.setMediaPlaybackRequiresUserGesture(false);
            try {
                CookieManager.getInstance().setAcceptCookie(true);
            } catch (Throwable ignored) {
            }
            wv.addJavascriptInterface(new Bridge(), "SoraAndroidVoice");
            wv.setWebChromeClient(new WebChromeClient() {
                @Override
                public void onPermissionRequest(PermissionRequest request) {
                    if (request == null) {
                        return;
                    }
                    String origin = request.getOrigin() == null ? "" : request.getOrigin().toString();
                    boolean granted = appCtx != null
                            && appCtx.checkSelfPermission("android.permission.RECORD_AUDIO")
                                    == PackageManager.PERMISSION_GRANTED;
                    if (granted && origin.startsWith("https://sora-voice.local")) {
                        MAIN.post(() -> {
                            try {
                                request.grant(new String[]{PermissionRequest.RESOURCE_AUDIO_CAPTURE});
                            } catch (Throwable ignored) {
                                try {
                                    request.deny();
                                } catch (Throwable ignored2) {
                                }
                            }
                        });
                    } else {
                        MAIN.post(() -> {
                            try {
                                request.deny();
                            } catch (Throwable ignored) {
                            }
                        });
                    }
                }
            });
            wv.setWebViewClient(new WebViewClient() {
                @Override
                public void onPageFinished(WebView view, String url) {
                    pageReady = true;
                    if (pendingJoinCall != null && webView != null) {
                        String js = pendingJoinCall;
                        pendingJoinCall = null;
                        webView.evaluateJavascript(js, null);
                    }
                }
            });
            Activity act = activityRef.get();
            if (act == null || act.isFinishing() || act.isDestroyed()) {
                act = SoraMainActivity.getCurrentActivity();
                if (act != null) {
                    activityRef = new WeakReference<>(act);
                }
            }
            if (act != null && !act.isFinishing() && !act.isDestroyed()) {
                act.addContentView(wv, new FrameLayout.LayoutParams(1, 1));
            }
            webView = wv;
            pageReady = false;
            wv.loadDataWithBaseURL(BASE_ORIGIN, VOICE_HTML, "text/html", "UTF-8", null);
        } catch (Throwable ignored) {
        }
    }

    private static void configureVoiceAudioRouting(Context ctx, boolean enable) {
        if (ctx == null) {
            return;
        }
        try {
            AudioManager am = (AudioManager) ctx.getApplicationContext().getSystemService(Context.AUDIO_SERVICE);
            if (am == null) {
                return;
            }
            if (!enable) {
                if (audioRouted) {
                    am.setSpeakerphoneOn(false);
                    am.setMode(AudioManager.MODE_NORMAL);
                    audioRouted = false;
                }
                return;
            }
            boolean hasHeadsetOrBt = false;
            AudioDeviceInfo[] outs = am.getDevices(AudioManager.GET_DEVICES_OUTPUTS);
            for (AudioDeviceInfo dev : outs) {
                int t = dev.getType();
                if (t == AudioDeviceInfo.TYPE_WIRED_HEADSET
                        || t == AudioDeviceInfo.TYPE_WIRED_HEADPHONES
                        || t == AudioDeviceInfo.TYPE_USB_HEADSET
                        || t == AudioDeviceInfo.TYPE_BLUETOOTH_A2DP
                        || t == AudioDeviceInfo.TYPE_BLUETOOTH_SCO
                        || (Build.VERSION.SDK_INT >= 31 && t == AudioDeviceInfo.TYPE_BLE_HEADSET)) {
                    hasHeadsetOrBt = true;
                    break;
                }
            }
            am.setMode(AudioManager.MODE_IN_COMMUNICATION);
            am.setSpeakerphoneOn(!hasHeadsetOrBt);
            audioRouted = true;
        } catch (Throwable ignored) {
        }
    }

    private static volatile String pendingPermUid;
    private static volatile String pendingPermSessionId;
    private static volatile boolean pendingPermMuted;
    private static volatile boolean pendingPermDeafened;
    private static volatile float pendingPermVol = 1.0f;

    public static void onPermissionResult(boolean granted, boolean permanentlyDenied) {
        if (!granted) {
            pendingPermUid = null;
            pendingPermSessionId = null;
            try {
                onNativeVoiceState(
                        false,
                        false,
                        false,
                        permanentlyDenied ? "permission_permanently_denied" : "permission_denied");
            } catch (Throwable ignored) {
            }
            return;
        }
        String uid = pendingPermUid;
        String sid = pendingPermSessionId;
        boolean m = pendingPermMuted;
        boolean d = pendingPermDeafened;
        float vol = pendingPermVol;
        pendingPermUid = null;
        pendingPermSessionId = null;
        if (uid != null && sid != null && appCtx != null) {
            try {
                onNativeVoiceState(false, m, d, "permission_granted_rejoin");
            } catch (Throwable ignored) {
            }
            join(appCtx, uid, sid, m, d, vol);
        } else {
            try {
                onNativeVoiceState(false, false, false, "permission_granted");
            } catch (Throwable ignored) {
            }
        }
    }

    public static void openAppSettings(Context ctx) {
        SoraMainActivity.openAppSettings(ctx != null ? ctx : appCtx);
    }

    public static void join(
            Context ctx,
            String myUid,
            String sessionId,
            boolean muted,
            boolean deafened,
            float voiceVolume) {
        if (ctx == null) {
            return;
        }
        appCtx = ctx.getApplicationContext();
        Activity liveAct = (ctx instanceof Activity)
                ? (Activity) ctx
                : SoraMainActivity.getCurrentActivity();
        if (liveAct != null) {
            activityRef = new WeakReference<>(liveAct);
        }
        boolean hasMicPerm = appCtx.checkSelfPermission("android.permission.RECORD_AUDIO")
                == PackageManager.PERMISSION_GRANTED;
        if (!hasMicPerm) {
            pendingPermUid = myUid;
            pendingPermSessionId = sessionId;
            pendingPermMuted = muted;
            pendingPermDeafened = deafened;
            pendingPermVol = voiceVolume;
            boolean requested = false;
            if (liveAct != null && !liveAct.isFinishing() && !liveAct.isDestroyed()) {
                try {
                    liveAct.runOnUiThread(() -> {
                        try {
                            liveAct.requestPermissions(
                                    new String[]{"android.permission.RECORD_AUDIO"},
                                    REQ_RECORD_AUDIO);
                        } catch (Throwable ignored) {
                        }
                    });
                    requested = true;
                } catch (Throwable ignored) {
                }
            }
            try {
                onNativeVoiceState(
                        false,
                        false,
                        false,
                        requested ? "permission_requested" : "permission_denied");
            } catch (Throwable ignored) {
            }
            return;
        }
        SoraPlaybackService.setVoiceActive(ctx, true);
        final String jsCall = "window.__soraVoiceJoin("
                + JSONObject.quote(myUid == null ? "" : myUid) + ","
                + JSONObject.quote(sessionId == null ? "" : sessionId) + ","
                + muted + "," + deafened + "," + voiceVolume + ");";
        MAIN.post(() -> {
            configureVoiceAudioRouting(appCtx, true);
            ensureWebViewOnUiThread();
            if (webView != null && pageReady) {
                webView.evaluateJavascript(jsCall, null);
            } else {
                pendingJoinCall = jsCall;
            }
        });
    }

    public static void leave(Context ctx) {
        if (ctx != null) {
            SoraPlaybackService.setVoiceActive(ctx, false);
        } else if (appCtx != null) {
            SoraPlaybackService.setVoiceActive(appCtx, false);
        }
        MAIN.post(() -> {
            pendingJoinCall = null;
            if (webView != null && pageReady) {
                try {
                    webView.evaluateJavascript("window.__soraVoiceLeave && window.__soraVoiceLeave(false);", null);
                } catch (Throwable ignored) {
                }
            }
            configureVoiceAudioRouting(appCtx, false);
        });
    }

    public static void setMuted(boolean muted) {
        MAIN.post(() -> {
            if (webView != null && pageReady) {
                try {
                    webView.evaluateJavascript("window.__soraVoiceMute && window.__soraVoiceMute(" + muted + ");", null);
                } catch (Throwable ignored) {
                }
            }
        });
    }

    public static void setDeafened(boolean deafened) {
        MAIN.post(() -> {
            if (webView != null && pageReady) {
                try {
                    webView.evaluateJavascript("window.__soraVoiceDeafen && window.__soraVoiceDeafen(" + deafened + ");", null);
                } catch (Throwable ignored) {
                }
            }
        });
    }

    public static void setVoiceVolume(float volume) {
        MAIN.post(() -> {
            if (webView != null && pageReady) {
                try {
                    webView.evaluateJavascript("window.__soraVoiceVolume && window.__soraVoiceVolume(" + volume + ");", null);
                } catch (Throwable ignored) {
                }
            }
        });
    }

    public static void syncPeersAndSignals(String peersJson, String signalsJson) {
        final String jsCall = "window.__soraVoiceSync && window.__soraVoiceSync("
                + JSONObject.quote(peersJson == null ? "[]" : peersJson) + ","
                + JSONObject.quote(signalsJson == null ? "[]" : signalsJson) + ");";
        MAIN.post(() -> {
            if (webView != null && pageReady) {
                try {
                    webView.evaluateJavascript(jsCall, null);
                } catch (Throwable ignored) {
                }
            }
        });
    }
}
