/* Spotube Vibe — Web Audio DSP Engine (Crossfade, 10-Band EQ, Normalize, Reverb, Speed, Visualizer) */

window.EQ_FREQS = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
window.EQ_LABELS = ["32", "64", "125", "250", "500", "1K", "2K", "4K", "8K", "16K"];

window.EQ_PRESETS = {
  flat: { name: "Flat", bands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
  bass: { name: "Bass Boost", bands: [7, 6, 4.5, 2, 0, 0, 0.5, 1, 1.5, 2] },
  pop: { name: "Pop", bands: [-1, 1.5, 3.5, 4, 2, -0.5, -1, 1.5, 2.5, 3] },
  vocal: { name: "Vocal", bands: [-2.5, -1.5, 0, 2.5, 4.5, 5, 3.5, 1.5, 0, -1] },
  acoustic: { name: "Acoustic", bands: [3, 2, 1, 0.5, 1.5, 1.5, 2.5, 3, 2.5, 1.5] },
  lofi: { name: "Lo-Fi", bands: [3, 4, 2.5, 0.5, -1, -2, -3.5, -5, -6.5, -8] },
  custom: { name: "Custom", bands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
};

class SpotubeAudioDSP {
  constructor(decks) {
    this.decks = decks;
    this.ctx = null;
    this.ready = false;
    this.failed = false;

    this.sources = [];
    this.deckGains = [];
    this.eqFilters = [];
    this.reverbDry = null;
    this.reverbWet = null;
    this.convolver = null;
    this.compDry = null;
    this.compWet = null;
    this.compressor = null;
    this.compMakeup = null;
    this.fadeGain = null;
    this.masterGain = null;
    this.analyser = null;
    this.freqData = null;

    this.volume = 0.85;
    this.muted = false;
    this.activeIdx = 0;
    this.crossfadeTimer = null;

    this.config = {
      crossfadeSec: 0,
      normalize: false,
      eqPreset: "flat",
      eqBands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
      speed: 1.0,
      preservePitch: true,
      reverb: 0,
      visualizer: "both",
    };
  }

  _buildImpulse(ctx, seconds = 2.1, decay = 2.8) {
    const rate = ctx.sampleRate;
    const length = Math.floor(rate * seconds);
    const buf = ctx.createBuffer(2, length, rate);
    for (let ch = 0; ch < 2; ch++) {
      const data = buf.getChannelData(ch);
      let lp = 0;
      for (let i = 0; i < length; i++) {
        const env = Math.pow(1 - i / length, decay);
        const white = Math.random() * 2 - 1;
        // Soft low-pass damping for warm studio hall tail
        lp = lp * 0.72 + white * 0.28;
        data[i] = lp * env * 0.55;
      }
    }
    return buf;
  }

  ensureInit() {
    if (this.ready) {
      if (this.ctx && this.ctx.state === "suspended") {
        this.ctx.resume().catch(() => {});
      }
      return true;
    }
    if (this.failed) return false;
    try {
      const AC = window.AudioContext || window.webkitAudioContext;
      if (!AC) {
        this.failed = true;
        return false;
      }
      const ctx = new AC();
      this.ctx = ctx;

      const mixBus = ctx.createGain();
      mixBus.gain.value = 1.0;

      // Connect both HTMLAudioElement decks into dedicated GainNodes
      this.sources = this.decks.map((el) => ctx.createMediaElementSource(el));
      this.deckGains = this.decks.map((_, idx) => {
        const g = ctx.createGain();
        g.gain.value = idx === this.activeIdx ? 1.0 : 0.0;
        return g;
      });
      this.sources.forEach((src, i) => {
        src.connect(this.deckGains[i]);
        this.deckGains[i].connect(mixBus);
        // Once attached to Web Audio, keep HTMLAudioElement unity gain and control via GainNodes
        this.decks[i].volume = 1.0;
      });

      // 10-band ISO Equalizer
      this.eqFilters = window.EQ_FREQS.map((freq, idx) => {
        const f = ctx.createBiquadFilter();
        f.type = idx === 0 ? "lowshelf" : idx === window.EQ_FREQS.length - 1 ? "highshelf" : "peaking";
        f.frequency.value = freq;
        f.Q.value = 1.4;
        f.gain.value = Number(this.config.eqBands[idx] || 0);
        return f;
      });
      let node = mixBus;
      for (const f of this.eqFilters) {
        node.connect(f);
        node = f;
      }

      // Parallel Dry / Wet Stereo Reverb
      const reverbOut = ctx.createGain();
      this.reverbDry = ctx.createGain();
      this.reverbWet = ctx.createGain();
      this.convolver = ctx.createConvolver();
      this.convolver.buffer = this._buildImpulse(ctx, 2.1, 2.8);

      node.connect(this.reverbDry);
      this.reverbDry.connect(reverbOut);

      node.connect(this.convolver);
      this.convolver.connect(this.reverbWet);
      this.reverbWet.connect(reverbOut);

      // Parallel Auto-Normalize (DynamicsCompressorNode) with glitch-free bypass
      const normOut = ctx.createGain();
      this.compDry = ctx.createGain();
      this.compWet = ctx.createGain();
      this.compressor = ctx.createDynamicsCompressor();
      this.compressor.threshold.value = -18;
      this.compressor.knee.value = 24;
      this.compressor.ratio.value = 4;
      this.compressor.attack.value = 0.005;
      this.compressor.release.value = 0.25;
      this.compMakeup = ctx.createGain();
      this.compMakeup.gain.value = 1.24;

      reverbOut.connect(this.compDry);
      this.compDry.connect(normOut);

      reverbOut.connect(this.compressor);
      this.compressor.connect(this.compMakeup);
      this.compMakeup.connect(this.compWet);
      this.compWet.connect(normOut);

      // Sleep-timer fade gain -> Master Volume -> Analyser -> Speakers
      this.fadeGain = ctx.createGain();
      this.fadeGain.gain.value = 1.0;
      this.masterGain = ctx.createGain();
      this.analyser = ctx.createAnalyser();
      this.analyser.fftSize = 256;
      this.analyser.smoothingTimeConstant = 0.8;
      this.freqData = new Uint8Array(this.analyser.frequencyBinCount);

      normOut.connect(this.fadeGain);
      this.fadeGain.connect(this.masterGain);
      this.masterGain.connect(this.analyser);
      this.analyser.connect(ctx.destination);

      this.ready = true;
      this.applyConfig(this.config);
      this.setMasterVolume(this.volume, this.muted);
      return true;
    } catch {
      this.failed = true;
      return false;
    }
  }

  applyConfig(patch = {}) {
    this.config = {
      ...this.config,
      ...patch,
      eqBands: Array.isArray(patch.eqBands)
        ? patch.eqBands.slice(0, 10).map((v) => Math.max(-12, Math.min(12, Number(v) || 0)))
        : this.config.eqBands,
    };
    while (this.config.eqBands.length < 10) this.config.eqBands.push(0);

    // Playback speed + pitch preservation works even before AudioContext starts
    const spd = Math.max(0.75, Math.min(1.5, Number(this.config.speed) || 1.0));
    const keepPitch = this.config.preservePitch !== false;
    this.decks.forEach((d) => {
      try {
        d.playbackRate = spd;
        d.defaultPlaybackRate = spd;
        if ("preservesPitch" in d) d.preservesPitch = keepPitch;
        if ("webkitPreservesPitch" in d) d.webkitPreservesPitch = keepPitch;
      } catch {}
    });

    if (!this.ready || !this.ctx) return;
    const now = this.ctx.currentTime;

    // Update 10-band EQ
    this.eqFilters.forEach((f, idx) => {
      f.gain.setTargetAtTime(Number(this.config.eqBands[idx] || 0), now, 0.02);
    });

    // Update Reverb wet/dry mix
    const rev = Math.max(0, Math.min(100, Number(this.config.reverb) || 0)) / 100;
    this.reverbDry.gain.setTargetAtTime(1 - rev * 0.42, now, 0.03);
    this.reverbWet.gain.setTargetAtTime(rev * 0.85, now, 0.03);

    // Update Auto-Normalize bypass
    const normOn = !!this.config.normalize;
    this.compDry.gain.setTargetAtTime(normOn ? 0.0 : 1.0, now, 0.03);
    this.compWet.gain.setTargetAtTime(normOn ? 1.0 : 0.0, now, 0.03);
  }

  setMasterVolume(vol, muted) {
    this.volume = Math.max(0, Math.min(1, Number(vol ?? 0.85)));
    this.muted = !!muted;
    const eff = this.muted ? 0 : this.volume;
    if (this.ready && this.ctx && this.masterGain) {
      this.decks.forEach((d) => { d.volume = 1.0; });
      this.masterGain.gain.setTargetAtTime(eff, this.ctx.currentTime, 0.015);
    } else {
      this.decks.forEach((d) => { d.volume = eff; });
    }
  }

  setActiveDeckImmediate(activeIdx) {
    this.activeIdx = activeIdx;
    this.cancelCrossfade(activeIdx);
  }

  cancelCrossfade(activeIdx) {
    if (this.crossfadeTimer) {
      clearTimeout(this.crossfadeTimer);
      this.crossfadeTimer = null;
    }
    this.activeIdx = activeIdx;
    if (this.ready && this.ctx && this.deckGains.length === 2) {
      const now = this.ctx.currentTime;
      this.deckGains.forEach((g, idx) => {
        g.gain.cancelScheduledValues(now);
        g.gain.setValueAtTime(idx === activeIdx ? 1.0 : 0.0, now);
      });
    }
  }

  startCrossfade(fromIdx, toIdx, durationSec, onFadeComplete) {
    this.cancelCrossfade(fromIdx);
    const dur = Math.max(0.5, Math.min(12, Number(durationSec) || 0));
    this.activeIdx = toIdx;

    if (this.ready && this.ctx && this.deckGains.length === 2) {
      const now = this.ctx.currentTime;
      const gOut = this.deckGains[fromIdx].gain;
      const gIn = this.deckGains[toIdx].gain;
      // Equal-power fade curve (prevents mid-transition loudness dip)
      const steps = 24;
      const curveOut = new Float32Array(steps);
      const curveIn = new Float32Array(steps);
      for (let i = 0; i < steps; i++) {
        const t = i / (steps - 1);
        curveOut[i] = Math.cos(t * Math.PI * 0.5);
        curveIn[i] = Math.sin(t * Math.PI * 0.5);
      }
      gOut.cancelScheduledValues(now);
      gIn.cancelScheduledValues(now);
      gOut.setValueAtTime(1.0, now);
      gIn.setValueAtTime(0.0001, now);
      gOut.setValueCurveAtTime(curveOut, now, dur);
      gIn.setValueCurveAtTime(curveIn, now, dur);
    }

    this.crossfadeTimer = setTimeout(() => {
      this.crossfadeTimer = null;
      if (this.ready && this.ctx && this.deckGains.length === 2) {
        const now = this.ctx.currentTime;
        this.deckGains[fromIdx].gain.setValueAtTime(0.0, now);
        this.deckGains[toIdx].gain.setValueAtTime(1.0, now);
      }
      if (onFadeComplete) onFadeComplete();
    }, dur * 1000 + 80);
  }

  setSleepFadeRatio(ratio) {
    const r = Math.max(0.001, Math.min(1, Number(ratio)));
    if (this.ready && this.ctx && this.fadeGain) {
      this.fadeGain.gain.setTargetAtTime(r, this.ctx.currentTime, 0.08);
    } else {
      const base = this.muted ? 0 : this.volume;
      this.decks.forEach((d) => { d.volume = Math.max(0, Math.min(1, base * r)); });
    }
  }

  resetSleepFade() {
    if (this.ready && this.ctx && this.fadeGain) {
      this.fadeGain.gain.setTargetAtTime(1.0, this.ctx.currentTime, 0.04);
    } else {
      this.setMasterVolume(this.volume, this.muted);
    }
  }

  getBassEnergy() {
    if (!this.ready || !this.analyser || !this.freqData) return 0;
    this.analyser.getByteFrequencyData(this.freqData);
    let sum = 0;
    const bins = 8;
    for (let i = 0; i < bins; i++) sum += this.freqData[i];
    return sum / (bins * 255);
  }

  getFrequencyBars(count = 36) {
    if (!this.ready || !this.analyser || !this.freqData) return null;
    this.analyser.getByteFrequencyData(this.freqData);
    const maxBin = Math.min(this.freqData.length - 1, 96);
    const out = new Float32Array(count);
    for (let i = 0; i < count; i++) {
      // Logarithmic mapping so bass & mid vocals distribute gracefully
      const start = Math.floor(Math.pow(i / count, 1.45) * maxBin);
      const end = Math.max(start + 1, Math.floor(Math.pow((i + 1) / count, 1.45) * maxBin));
      let acc = 0;
      for (let b = start; b < end && b < this.freqData.length; b++) acc += this.freqData[b];
      out[i] = acc / ((end - start) * 255);
    }
    return out;
  }

  isDspActive() {
    const c = this.config;
    const eqChanged = (c.eqBands || []).some((v) => Math.abs(Number(v)) >= 0.5);
    return !!(
      eqChanged ||
      c.normalize ||
      Number(c.crossfadeSec || 0) > 0 ||
      Number(c.reverb || 0) > 0 ||
      Math.abs((Number(c.speed) || 1) - 1) >= 0.02
    );
  }
}

window.SpotubeAudioDSP = SpotubeAudioDSP;
