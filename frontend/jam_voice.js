/* Sora Jam — Peer-to-Peer WebRTC Opus Voice Chat Engine (STUN + Complete-ICE Mesh + VAD + Auto-Duck) */
(function () {
  const ICE_SERVERS = [
    { urls: ["stun:stun.l.google.com:19302", "stun:stun1.l.google.com:19302", "stun:stun2.l.google.com:19302"] },
    { urls: ["stun:stun.cloudflare.com:3478"] },
  ];
  const ICE_GATHER_WAIT_MS = 1500;
  const VOICE_POLL_INTERVAL_MS = 1000;
  const VAD_TICK_MS = 120;
  const VAD_THRESHOLD = 14; // 0..255 byte frequency avg

  function makeSessionId() {
    if (window.crypto?.randomUUID) return window.crypto.randomUUID().replace(/-/g, "").slice(0, 16);
    return `vs_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 8)}`;
  }

  function clampVol(v) {
    const n = Number(v);
    if (!Number.isFinite(n)) return 1.0;
    return Math.max(0, Math.min(1.5, n));
  }

  function loadStoredVoiceVol() {
    try {
      const raw = localStorage.getItem("sora_jam_voice_vol");
      return raw != null ? clampVol(raw) : 1.0;
    } catch {
      return 1.0;
    }
  }

  function loadStoredAutoDuck() {
    try {
      const raw = localStorage.getItem("sora_jam_voice_duck");
      return raw == null ? true : raw !== "0";
    } catch {
      return true;
    }
  }

  function waitIceComplete(pc, timeoutMs = ICE_GATHER_WAIT_MS) {
    if (!pc || pc.iceGatheringState === "complete") return Promise.resolve();
    return new Promise((resolve) => {
      let done = false;
      const finish = () => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        pc.removeEventListener("icegatheringstatechange", onState);
        pc.removeEventListener("icecandidate", onCand);
        resolve();
      };
      const onState = () => {
        if (pc.iceGatheringState === "complete") finish();
      };
      const onCand = (ev) => {
        if (!ev.candidate) finish();
      };
      const timer = setTimeout(finish, timeoutMs);
      pc.addEventListener("icegatheringstatechange", onState);
      pc.addEventListener("icecandidate", onCand);
    });
  }

  function computeAnalyserLevel(analyser, buf) {
    if (!analyser || !buf) return 0;
    try {
      analyser.getByteFrequencyData(buf);
      let sum = 0;
      const bins = Math.min(buf.length, 32);
      for (let i = 0; i < bins; i++) sum += buf[i];
      return bins ? sum / bins : 0;
    } catch {
      return 0;
    }
  }

  const voice = {
    inVoice: false,
    connecting: false,
    myUid: "",
    sessionId: "",
    muted: false,
    deafened: false,
    autoDuck: loadStoredAutoDuck(),
    voiceVolume: loadStoredVoiceVol(),
    error: "",
    errorKind: "",
    remotePeers: [],
    speakingUids: new Set(),
    peerConnStates: new Map(),

    _localStream: null,
    _audioCtx: null,
    _localSource: null,
    _localAnalyser: null,
    _localBuf: null,
    _peers: new Map(),
    _pollTimer: null,
    _vadTimer: null,
    _duckRestoreTimer: null,
    _ducked: false,
    _polling: false,
    _lastSentSpeaking: false,
    _listeners: new Set(),

    onChange(cb) {
      if (typeof cb === "function") this._listeners.add(cb);
      return () => this._listeners.delete(cb);
    },

    _emit() {
      const snap = this.getState();
      this._listeners.forEach((cb) => {
        try {
          cb(snap);
        } catch {}
      });
    },

    getState() {
      return {
        inVoice: this.inVoice,
        connecting: this.connecting,
        myUid: this.myUid,
        sessionId: this.sessionId,
        muted: this.muted,
        deafened: this.deafened,
        autoDuck: this.autoDuck,
        voiceVolume: this.voiceVolume,
        error: this.error,
        errorKind: this.errorKind,
        remotePeers: this.remotePeers,
        speakingUids: new Set(this.speakingUids),
        peerConnStates: new Map(this.peerConnStates),
      };
    },

    async _apiJson(url, opts = {}) {
      const resp = await fetch(url, {
        ...opts,
        headers: { "Content-Type": "application/json", ...(opts.headers || {}) },
      });
      const data = await resp.json().catch(() => ({}));
      if (!resp.ok) throw new Error(data.detail || `HTTP ${resp.status}`);
      return data;
    },

    _ensureAudioContext() {
      if (!this._audioCtx || this._audioCtx.state === "closed") {
        const AC = window.AudioContext || window.webkitAudioContext;
        if (AC) this._audioCtx = new AC();
      }
      if (this._audioCtx && this._audioCtx.state === "suspended") {
        this._audioCtx.resume().catch(() => {});
      }
      return this._audioCtx;
    },

    _applyDuck(active) {
      if (!this.inVoice || !this.autoDuck || this.deafened) active = false;
      if (active) {
        if (this._duckRestoreTimer) {
          clearTimeout(this._duckRestoreTimer);
          this._duckRestoreTimer = null;
        }
        if (!this._ducked && window.player?.dsp) {
          this._ducked = true;
          const baseVol = Math.max(0, Math.min(1, Number(window.appState?.volume ?? 0.85)));
          window.player.dsp.setMasterVolume(baseVol * 0.45, !!window.appState?.muted);
        }
      } else if (this._ducked && !this._duckRestoreTimer) {
        this._duckRestoreTimer = setTimeout(() => {
          this._duckRestoreTimer = null;
          if (!this._ducked) return;
          this._ducked = false;
          window.player?.applyVolume?.();
        }, 700);
      }
    },

    _forceRestoreMusicVolume() {
      if (this._duckRestoreTimer) {
        clearTimeout(this._duckRestoreTimer);
        this._duckRestoreTimer = null;
      }
      if (this._ducked) {
        this._ducked = false;
        window.player?.applyVolume?.();
      }
    },

    async join(myUid) {
      if (this.inVoice || this.connecting) return;
      if (!navigator.mediaDevices?.getUserMedia || typeof RTCPeerConnection === "undefined") {
        this.errorKind = "unsupported";
        this.error = "Trình duyệt nhúng hiện không hỗ trợ micro WebRTC.";
        this._emit();
        return;
      }
      this.connecting = true;
      this.error = "";
      this.errorKind = "";
      this.myUid = String(myUid || "");
      const mySid = makeSessionId();
      this.sessionId = mySid;
      this._emit();

      let permState = "";
      try {
        const p = await navigator.permissions?.query({ name: "microphone" });
        permState = String(p?.state || "");
      } catch {}
      if (this.sessionId !== mySid || !this.connecting) return;

      try {
        const stream = await navigator.mediaDevices.getUserMedia({
          audio: {
            echoCancellation: true,
            noiseSuppression: true,
            autoGainControl: true,
            channelCount: 1,
          },
          video: false,
        });
        if (this.sessionId !== mySid || !this.connecting) {
          stream.getTracks().forEach((t) => { try { t.stop(); } catch {} });
          return;
        }
        this._localStream = stream;
        this._applyMicTrackEnabled();

        const ctx = this._ensureAudioContext();
        if (ctx) {
          try {
            this._localSource = ctx.createMediaStreamSource(stream);
            this._localAnalyser = ctx.createAnalyser();
            this._localAnalyser.fftSize = 128;
            this._localSource.connect(this._localAnalyser);
            this._localBuf = new Uint8Array(this._localAnalyser.frequencyBinCount);
          } catch {}
        }

        const joinRes = await this._apiJson("/api/jam/voice/join", {
          method: "POST",
          body: JSON.stringify({
            sessionId: this.sessionId,
            muted: this.muted,
            deafened: this.deafened,
          }),
        });
        if (this.sessionId !== mySid || !this.connecting) {
          this._teardownMedia();
          fetch("/api/jam/voice/leave", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({}),
          }).catch(() => {});
          return;
        }

        this.inVoice = true;
        this.connecting = false;
        this.remotePeers = Array.isArray(joinRes.voicePeers) ? joinRes.voicePeers : [];
        this._startTimers();
        await this._reconcilePeers(this.remotePeers, Array.isArray(joinRes.signals) ? joinRes.signals : []);
        this._emit();
      } catch (err) {
        this.connecting = false;
        this.inVoice = false;
        this._teardownMedia();
        const errName = String(err?.name || "");
        const msg = String(err?.message || err || "");
        if (errName === "NotAllowedError" || errName === "PermissionDeniedError" || permState === "denied" || /permission|notallowed|denied/i.test(msg)) {
          this.errorKind = "denied";
          this.error = "Bạn chưa cấp quyền Micro cho Sora. Bấm Mở Cài đặt Micro hoặc kiểm tra quyền Windows rồi Thử lại.";
        } else if (errName === "NotFoundError" || errName === "DevicesNotFoundError" || /notfound|device/i.test(msg)) {
          this.errorKind = "not_found";
          this.error = "Không tìm thấy thiết bị Micro trên máy.";
        } else if (errName === "NotReadableError" || errName === "TrackStartError" || /notreadable|in use|busy/i.test(msg)) {
          this.errorKind = "in_use";
          this.error = "Micro đang được ứng dụng khác chiếm dụng hoặc bị khóa phần cứng.";
        } else {
          this.errorKind = "error";
          this.error = msg || "Không vào được kênh thoại.";
        }
        this._emit();
      }
    },

    async leave(opts = {}) {
      const { skipRemote = false } = opts || {};
      const wasIn = this.inVoice || this.connecting;
      this.sessionId = makeSessionId();
      this.inVoice = false;
      this.connecting = false;
      this._stopTimers();
      this._forceRestoreMusicVolume();
      this._closeAllPeers();
      this._teardownMedia();
      this.speakingUids.clear();
      this.peerConnStates.clear();
      this.remotePeers = [];
      this._lastSentSpeaking = false;
      this._emit();
      if (wasIn && !skipRemote) {
        await fetch("/api/jam/voice/leave", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({}),
        }).catch(() => {});
      }
    },

    _applyMicTrackEnabled() {
      const enable = !this.muted && !this.deafened;
      this._localStream?.getAudioTracks().forEach((tr) => {
        tr.enabled = enable;
      });
    },

    _applyRemoteOutputVolume() {
      const eff = this.deafened ? 0 : this.voiceVolume;
      this._peers.forEach((entry) => {
        if (entry.gainNode) {
          entry.gainNode.gain.value = eff;
        } else if (entry.audioEl) {
          entry.audioEl.muted = this.deafened;
          entry.audioEl.volume = Math.min(1, eff);
        }
      });
    },

    async setMuted(nextMuted) {
      this.muted = !!nextMuted;
      if (!this.muted && this.deafened) this.deafened = false;
      this._applyMicTrackEnabled();
      this._applyRemoteOutputVolume();
      this._emit();
      if (this.inVoice) {
        await this._apiJson("/api/jam/voice/state", {
          method: "POST",
          body: JSON.stringify({ muted: this.muted, deafened: this.deafened, speaking: false }),
        }).catch(() => {});
      }
    },

    async setDeafened(nextDeaf) {
      this.deafened = !!nextDeaf;
      this._applyMicTrackEnabled();
      this._applyRemoteOutputVolume();
      if (this.deafened) this._applyDuck(false);
      this._emit();
      if (this.inVoice) {
        await this._apiJson("/api/jam/voice/state", {
          method: "POST",
          body: JSON.stringify({ muted: this.muted, deafened: this.deafened, speaking: false }),
        }).catch(() => {});
      }
    },

    setVoiceVolume(vol) {
      this.voiceVolume = clampVol(vol);
      try {
        localStorage.setItem("sora_jam_voice_vol", String(this.voiceVolume));
      } catch {}
      this._applyRemoteOutputVolume();
      this._emit();
    },

    setAutoDuck(enabled) {
      this.autoDuck = !!enabled;
      try {
        localStorage.setItem("sora_jam_voice_duck", this.autoDuck ? "1" : "0");
      } catch {}
      if (!this.autoDuck) this._forceRestoreMusicVolume();
      this._emit();
    },

    _teardownMedia() {
      try {
        this._localSource?.disconnect();
      } catch {}
      this._localSource = null;
      this._localAnalyser = null;
      this._localBuf = null;
      if (this._localStream) {
        this._localStream.getTracks().forEach((tr) => {
          try {
            tr.stop();
          } catch {}
        });
        this._localStream = null;
      }
      if (this._audioCtx && this._audioCtx.state !== "closed") {
        this._audioCtx.close().catch(() => {});
        this._audioCtx = null;
      }
    },

    _closePeer(uid) {
      const entry = this._peers.get(uid);
      if (!entry) return;
      this._peers.delete(uid);
      this.peerConnStates.delete(uid);
      this.speakingUids.delete(uid);
      try {
        entry.sourceNode?.disconnect();
      } catch {}
      try {
        entry.pc?.close();
      } catch {}
      try {
        if (entry.audioEl) {
          entry.audioEl.srcObject = null;
          entry.audioEl.remove();
        }
      } catch {}
    },

    _closeAllPeers() {
      Array.from(this._peers.keys()).forEach((uid) => this._closePeer(uid));
    },

    _createPeerEntry(remoteUid, remoteSessionId) {
      this._closePeer(remoteUid);
      const pc = new RTCPeerConnection({ iceServers: ICE_SERVERS });
      const entry = {
        uid: remoteUid,
        pc,
        remoteSessionId: remoteSessionId || "",
        sentOfferSession: "",
        handledOfferSession: "",
        handledAnswerSession: "",
        audioEl: null,
        sourceNode: null,
        gainNode: null,
        analyser: null,
        buf: null,
        negotiating: false,
      };

      if (this._localStream) {
        this._localStream.getAudioTracks().forEach((tr) => {
          try {
            pc.addTrack(tr, this._localStream);
          } catch {}
        });
      }

      pc.onconnectionstatechange = () => {
        if (!this.inVoice) return;
        this.peerConnStates.set(remoteUid, pc.connectionState || "connecting");
        if (pc.connectionState === "failed") {
          // Allow fresh renegotiation on next poll if connection failed
          entry.sentOfferSession = "";
          entry.handledOfferSession = "";
        }
        this._emit();
      };

      pc.ontrack = (ev) => {
        const stream = ev.streams?.[0] || new MediaStream([ev.track]);
        if (!entry.audioEl) {
          const el = document.createElement("audio");
          el.autoplay = true;
          el.playsInline = true;
          el.style.display = "none";
          document.body.appendChild(el);
          entry.audioEl = el;
        }
        entry.audioEl.srcObject = stream;

        const ctx = this._ensureAudioContext();
        if (ctx && !entry.gainNode) {
          try {
            entry.audioEl.volume = 0; // Routed cleanly through WebAudio GainNode so 0..150% gain + analyser work
            const src = ctx.createMediaStreamSource(stream);
            const gain = ctx.createGain();
            const analyser = ctx.createAnalyser();
            analyser.fftSize = 128;
            gain.gain.value = this.deafened ? 0 : this.voiceVolume;
            src.connect(analyser);
            analyser.connect(gain);
            gain.connect(ctx.destination);
            entry.sourceNode = src;
            entry.gainNode = gain;
            entry.analyser = analyser;
            entry.buf = new Uint8Array(analyser.frequencyBinCount);
          } catch {
            entry.audioEl.muted = this.deafened;
            entry.audioEl.volume = Math.min(1, this.voiceVolume);
          }
        } else {
          entry.audioEl.muted = this.deafened;
          entry.audioEl.volume = Math.min(1, this.voiceVolume);
        }
        entry.audioEl.play?.().catch(() => {});
      };

      this._peers.set(remoteUid, entry);
      this.peerConnStates.set(remoteUid, "connecting");
      return entry;
    },

    async _sendSignal(toUid, sessionId, kind, sdp) {
      await this._apiJson("/api/jam/voice/signal", {
        method: "POST",
        body: JSON.stringify({ toUid, sessionId, kind, sdp }),
      });
    },

    async _reconcilePeers(peersList, signals) {
      if (!this.inVoice || !this.myUid) return;
      const remotes = (peersList || []).filter((p) => p && p.uid && p.uid !== this.myUid);
      const activeSet = new Set(remotes.map((p) => p.uid));

      // Remove disconnected peers
      Array.from(this._peers.keys()).forEach((uid) => {
        if (!activeSet.has(uid)) this._closePeer(uid);
      });

      const signalByFrom = new Map();
      (signals || []).forEach((s) => {
        if (s && s.fromUid && s.toUid === this.myUid) signalByFrom.set(s.fromUid, s);
      });

      for (const peer of remotes) {
        const uid = peer.uid;
        let entry = this._peers.get(uid);
        if (!entry || (peer.sessionId && entry.remoteSessionId && entry.remoteSessionId !== peer.sessionId)) {
          entry = this._createPeerEntry(uid, peer.sessionId);
        } else if (peer.sessionId && !entry.remoteSessionId) {
          entry.remoteSessionId = peer.sessionId;
        }
        if (entry.negotiating) continue;

        const isOfferer = this.myUid < uid;
        const incoming = signalByFrom.get(uid);

        if (isOfferer) {
          const offerKey = `${this.sessionId}:${peer.sessionId || ""}`;
          if (entry.sentOfferSession !== offerKey) {
            entry.negotiating = true;
            try {
              const offer = await entry.pc.createOffer({ offerToReceiveAudio: true });
              await entry.pc.setLocalDescription(offer);
              await waitIceComplete(entry.pc);
              const fullSdp = entry.pc.localDescription?.sdp || offer.sdp;
              await this._sendSignal(uid, this.sessionId, "offer", fullSdp);
              entry.sentOfferSession = offerKey;
            } catch {} finally {
              entry.negotiating = false;
            }
          }
          if (
            incoming &&
            incoming.kind === "answer" &&
            incoming.sessionId === this.sessionId &&
            entry.handledAnswerSession !== offerKey
          ) {
            try {
              await entry.pc.setRemoteDescription({ type: "answer", sdp: incoming.sdp });
              entry.handledAnswerSession = offerKey;
            } catch {}
          }
        } else {
          // Answerer waits for remote offer matching peer session (or newer SDP after ICE failure)
          const offerSig = incoming && incoming.kind === "offer" && incoming.sdp
            ? `${incoming.sessionId}:${incoming.sdp.length}:${incoming.sdp.slice(-48)}`
            : "";
          if (
            offerSig &&
            entry.handledOfferSession !== offerSig
          ) {
            entry.negotiating = true;
            try {
              if (entry.pc.signalingState !== "stable" && entry.pc.signalingState !== "have-remote-offer") {
                entry = this._createPeerEntry(uid, peer.sessionId || incoming.sessionId);
              }
              await entry.pc.setRemoteDescription({ type: "offer", sdp: incoming.sdp });
              const answer = await entry.pc.createAnswer();
              await entry.pc.setLocalDescription(answer);
              await waitIceComplete(entry.pc);
              const fullSdp = entry.pc.localDescription?.sdp || answer.sdp;
              await this._sendSignal(uid, incoming.sessionId, "answer", fullSdp);
              entry.handledOfferSession = offerSig;
            } catch {} finally {
              entry.negotiating = false;
            }
          }
        }
      }
    },

    _startTimers() {
      this._stopTimers();
      const pollLoop = async () => {
        if (!this.inVoice) return;
        if (!this._polling) {
          this._polling = true;
          try {
            const data = await this._apiJson("/api/jam/voice/poll");
            if (this.inVoice) {
              this.remotePeers = Array.isArray(data.voicePeers) ? data.voicePeers : [];
              await this._reconcilePeers(
                this.remotePeers,
                Array.isArray(data.signals) ? data.signals : []
              );
              this._emit();
            }
          } catch {} finally {
            this._polling = false;
          }
        }
        if (this.inVoice) {
          this._pollTimer = setTimeout(pollLoop, VOICE_POLL_INTERVAL_MS);
        }
      };
      this._pollTimer = setTimeout(pollLoop, VOICE_POLL_INTERVAL_MS);

      this._vadTimer = setInterval(() => {
        if (!this.inVoice) return;
        const nextSpeaking = new Set();
        const selfAllowed = !this.muted && !this.deafened;
        const selfLvl = selfAllowed ? computeAnalyserLevel(this._localAnalyser, this._localBuf) : 0;
        const selfSpeaking = selfLvl >= VAD_THRESHOLD;
        if (selfSpeaking && this.myUid) nextSpeaking.add(this.myUid);

        let anyRemoteSpeaking = false;
        this._peers.forEach((entry, uid) => {
          const lvl = !this.deafened ? computeAnalyserLevel(entry.analyser, entry.buf) : 0;
          if (lvl >= VAD_THRESHOLD) {
            nextSpeaking.add(uid);
            anyRemoteSpeaking = true;
          }
        });

        // Also reflect remote peer Firestore speaking flag if local analyser isn't ready
        this.remotePeers.forEach((p) => {
          if (p && p.uid && p.uid !== this.myUid && p.speaking) {
            nextSpeaking.add(p.uid);
            anyRemoteSpeaking = true;
          }
        });

        this._applyDuck(anyRemoteSpeaking);

        if (selfSpeaking !== this._lastSentSpeaking) {
          this._lastSentSpeaking = selfSpeaking;
          this._apiJson("/api/jam/voice/state", {
            method: "POST",
            body: JSON.stringify({ muted: this.muted, deafened: this.deafened, speaking: selfSpeaking }),
          }).catch(() => {});
        }

        const changed =
          nextSpeaking.size !== this.speakingUids.size ||
          Array.from(nextSpeaking).some((id) => !this.speakingUids.has(id));
        if (changed) {
          this.speakingUids = nextSpeaking;
          this._emit();
        }
      }, VAD_TICK_MS);
    },

    _stopTimers() {
      if (this._pollTimer) {
        clearTimeout(this._pollTimer);
        this._pollTimer = null;
      }
      if (this._vadTimer) {
        clearInterval(this._vadTimer);
        this._vadTimer = null;
      }
    },
  };

  window.SoraJamVoice = voice;
})();
