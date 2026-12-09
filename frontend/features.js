/* Spotube Vibe — Pro Features Controller
 * Audio Studio (10-Band EQ, Crossfade, Auto-Normalize, Speed/Reverb, Visualizer),
 * Focus Lyrics, Bilingual Lyrics, Sleep Timer, Context Menu, Playlists CRUD,
 * Recently Played, Smart Offline & Batch Downloads, Mini Wrapped Stats,
 * Mini-Player Always-on-Top, System Tray actions & Discord Rich Presence.
 */

(function () {
  /* ========================================================================
     1. AUDIO PRO STUDIO MODAL (10-Band EQ, Crossfade, Normalize, Speed/Reverb)
     ======================================================================== */
  function updateDspIndicator() {
    const btn = $("#btn-dsp");
    if (!btn) return;
    const on = player.dsp.isDspActive();
    btn.classList.toggle("dsp-on", on);
  }
  window.__updateDspIndicator = updateDspIndicator;

  function openDspModal() {
    const backdrop = $("#dsp-modal-backdrop");
    const card = $("#dsp-modal");
    if (!backdrop || !card) return;
    renderDspModalContent(card);
    backdrop.style.display = "flex";
  }
  window.__openDspModal = openDspModal;

  function closeDspModal() {
    const b = $("#dsp-modal-backdrop");
    if (b) b.style.display = "none";
  }

  function renderDspModalContent(card) {
    const c = appState.audioDsp;
    const bands = Array.isArray(c.eqBands) && c.eqBands.length === 10 ? c.eqBands : [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    const isSlowed = Number(c.speed) <= 0.88 && Number(c.reverb) >= 25;

    card.innerHTML = `
      <div class="modal-header">
        <div>
          <h3>Audio Pro Studio</h3>
          <div class="setting-desc">Equalizer 10-band, Crossfade mượt, Auto-Normalize &amp; Slowed + Reverb</div>
        </div>
        <button class="icon-btn subtle" id="dsp-close-btn" title="Đóng">
          <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
        </button>
      </div>

      <div class="eq-preset-row">
        ${Object.entries(window.EQ_PRESETS || {}).map(([k, p]) =>
          `<button class="filter-pill ${c.eqPreset === k ? "active" : ""}" data-eq-preset="${k}">${esc(p.name)}</button>`
        ).join("")}
        <button class="chip-btn" id="dsp-reset-all" style="margin-left:auto">Đặt lại mặc định</button>
      </div>

      <div class="eq-bands-grid">
        ${window.EQ_LABELS.map((lbl, idx) => {
          const val = Number(bands[idx] || 0);
          return `
            <div class="eq-band-col">
              <span class="eq-db-val" id="eq-val-${idx}">${val > 0 ? "+" : ""}${val.toFixed(1)}</span>
              <div class="eq-slider-wrap">
                <input type="range" class="eq-vslider" data-band="${idx}" min="-12" max="12" step="0.5" value="${val}" />
              </div>
              <span class="eq-freq-lbl">${lbl}</span>
            </div>`;
        }).join("")}
      </div>

      <div class="dsp-controls-grid">
        <div class="dsp-card">
          <div class="dsp-slider-row">
            <div class="dsp-slider-head">
              <span>Crossfade chuyển bài</span>
              <span class="val" id="dsp-xfade-val">${Number(c.crossfadeSec || 0) === 0 ? "Tắt" : `${c.crossfadeSec}s`}</span>
            </div>
            <input type="range" class="dsp-range" id="dsp-xfade-range" min="0" max="12" step="1" value="${Number(c.crossfadeSec || 0)}" />
          </div>

          <div class="setting-row">
            <div>
              <div style="font-size:13px;font-weight:600">Cân bằng âm lượng (Auto-Normalize)</div>
              <div class="setting-desc">Đồng đều âm lượng giữa MV to &amp; Audio nhỏ</div>
            </div>
            <label class="switch"><input type="checkbox" id="dsp-norm-chk" ${c.normalize ? "checked" : ""} /><span class="switch-slider"></span></label>
          </div>

          <div class="dsp-slider-row">
            <div class="dsp-slider-head"><span>Audio Visualizer theo nhịp bass</span></div>
            <div class="segmented" style="justify-content:space-between">
              ${[["both", "Cả hai"], ["glow", "Quầng sáng"], ["bars", "Sóng"], ["off", "Tắt"]].map(([k, lbl]) =>
                `<button class="seg-btn ${c.visualizer === k ? "active" : ""}" style="padding:5px 10px;font-size:11.5px" data-dsp-viz="${k}">${lbl}</button>`
              ).join("")}
            </div>
          </div>
        </div>

        <div class="dsp-card">
          <div class="dsp-slider-row">
            <div class="dsp-slider-head">
              <span>Tốc độ phát (Speed)</span>
              <span class="val" id="dsp-speed-val">${Number(c.speed || 1).toFixed(2)}x</span>
            </div>
            <input type="range" class="dsp-range" id="dsp-speed-range" min="0.75" max="1.5" step="0.05" value="${Number(c.speed || 1)}" />
          </div>

          <div class="dsp-slider-row">
            <div class="dsp-slider-head">
              <span>Hiệu ứng không gian (Reverb)</span>
              <span class="val" id="dsp-reverb-val">${Number(c.reverb || 0)}%</span>
            </div>
            <input type="range" class="dsp-range" id="dsp-reverb-range" min="0" max="100" step="2" value="${Number(c.reverb || 0)}" />
          </div>

          <div class="setting-row">
            <div style="font-size:12.5px;font-weight:600">Giữ nguyên tông giọng (Preserve Pitch)</div>
            <label class="switch"><input type="checkbox" id="dsp-pitch-chk" ${c.preservePitch !== false ? "checked" : ""} /><span class="switch-slider"></span></label>
          </div>

          <button class="slowed-btn ${isSlowed ? "active" : ""}" id="dsp-slowed-btn">
            ✨ ${isSlowed ? "Đang bật: Slowed + Reverb (Bấm để tắt)" : "Bật nhanh: Slowed + Reverb (0.85x)"}
          </button>
        </div>
      </div>
    `;

    card.querySelector("#dsp-close-btn").addEventListener("click", closeDspModal);

    card.querySelectorAll("[data-eq-preset]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const key = btn.dataset.eqPreset;
        const preset = window.EQ_PRESETS[key];
        if (!preset) return;
        player.dsp.ensureInit();
        const nextBands = key === "custom" ? [...appState.audioDsp.eqBands] : [...preset.bands];
        player.applyDspConfig({ eqPreset: key, eqBands: nextBands });
        scheduleSaveState();
        renderDspModalContent(card);
      });
    });

    card.querySelector("#dsp-reset-all").addEventListener("click", () => {
      player.applyDspConfig({
        crossfadeSec: 0,
        normalize: false,
        eqPreset: "flat",
        eqBands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        speed: 1.0,
        preservePitch: true,
        reverb: 0,
      });
      scheduleSaveState();
      renderDspModalContent(card);
      toast("Đã đặt lại toàn bộ cấu hình âm thanh");
    });

    card.querySelectorAll(".eq-vslider").forEach((inp) => {
      inp.addEventListener("input", () => {
        player.dsp.ensureInit();
        const idx = Number(inp.dataset.band);
        const val = Number(inp.value);
        const nextBands = [...appState.audioDsp.eqBands];
        nextBands[idx] = val;
        const lbl = card.querySelector(`#eq-val-${idx}`);
        if (lbl) lbl.textContent = `${val > 0 ? "+" : ""}${val.toFixed(1)}`;
        player.applyDspConfig({ eqPreset: "custom", eqBands: nextBands });
        card.querySelectorAll("[data-eq-preset]").forEach((b) => b.classList.toggle("active", b.dataset.eqPreset === "custom"));
      });
      inp.addEventListener("change", () => scheduleSaveState());
    });

    const xfadeInp = card.querySelector("#dsp-xfade-range");
    xfadeInp.addEventListener("input", () => {
      const v = Number(xfadeInp.value);
      card.querySelector("#dsp-xfade-val").textContent = v === 0 ? "Tắt" : `${v}s`;
      player.applyDspConfig({ crossfadeSec: v });
    });
    xfadeInp.addEventListener("change", () => scheduleSaveState());

    card.querySelector("#dsp-norm-chk").addEventListener("change", (e) => {
      player.dsp.ensureInit();
      player.applyDspConfig({ normalize: e.target.checked });
      scheduleSaveState();
    });

    card.querySelectorAll("[data-dsp-viz]").forEach((b) => {
      b.addEventListener("click", () => {
        const mode = b.dataset.dspViz;
        player.applyDspConfig({ visualizer: mode });
        scheduleSaveState();
        const wrap = $("#np-viz-wrap");
        if (wrap) wrap.style.display = (mode === "off" || mode === "glow") ? "none" : "";
        if (mode === "off" || mode === "bars") {
          document.documentElement.style.setProperty("--viz-bass", "0");
        }
        renderDspModalContent(card);
      });
    });

    const spdInp = card.querySelector("#dsp-speed-range");
    spdInp.addEventListener("input", () => {
      const v = Number(spdInp.value);
      card.querySelector("#dsp-speed-val").textContent = `${v.toFixed(2)}x`;
      player.applyDspConfig({ speed: v });
    });
    spdInp.addEventListener("change", () => scheduleSaveState());

    const revInp = card.querySelector("#dsp-reverb-range");
    revInp.addEventListener("input", () => {
      player.dsp.ensureInit();
      const v = Number(revInp.value);
      card.querySelector("#dsp-reverb-val").textContent = `${v}%`;
      player.applyDspConfig({ reverb: v });
    });
    revInp.addEventListener("change", () => scheduleSaveState());

    card.querySelector("#dsp-pitch-chk").addEventListener("change", (e) => {
      player.applyDspConfig({ preservePitch: e.target.checked });
      scheduleSaveState();
    });

    card.querySelector("#dsp-slowed-btn").addEventListener("click", () => {
      player.dsp.ensureInit();
      if (isSlowed) {
        player.applyDspConfig({ speed: 1.0, reverb: 0, preservePitch: true });
        toast("Đã tắt chế độ Slowed + Reverb");
      } else {
        player.applyDspConfig({ speed: 0.85, reverb: 40, preservePitch: false });
        toast("✨ Đã bật Slowed + Reverb (0.85x)");
      }
      scheduleSaveState();
      renderDspModalContent(card);
    });
  }

  /* ========================================================================
     2. REAL-TIME BASS-REACTIVE AUDIO VISUALIZER
     ======================================================================== */
  let vizRaf = null;
  let smoothBass = 0;

  function drawVizCanvas(canvas, bars, alphaScale = 0.85) {
    if (!canvas || !bars) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const w = canvas.width;
    const h = canvas.height;
    ctx.clearRect(0, 0, w, h);

    const style = getComputedStyle(document.documentElement);
    const accent = style.getPropertyValue("--accent-ready").trim() || "#22c55e";
    const count = bars.length;
    const gap = 4;
    const bw = Math.max(2, (w - gap * (count - 1)) / count);

    ctx.fillStyle = accent;
    for (let i = 0; i < count; i++) {
      const mag = Math.max(0.06, Math.min(1, bars[i] * 1.15));
      const bh = Math.max(3, mag * (h - 4));
      const x = i * (bw + gap);
      const y = h - bh;
      ctx.globalAlpha = (0.28 + mag * 0.65) * alphaScale;
      ctx.beginPath();
      if (ctx.roundRect) ctx.roundRect(x, y, bw, bh, 3);
      else ctx.rect(x, y, bw, bh);
      ctx.fill();
    }
    ctx.globalAlpha = 1;
  }

  function startVisualizerLoop() {
    if (vizRaf !== null) return;
    const tick = () => {
      const mode = appState.audioDsp?.visualizer || "both";
      const isPlaying = !player.active.paused && !player.active.ended;
      if (mode === "off" || !isPlaying || !player.dsp.ready) {
        smoothBass *= 0.84;
        if (smoothBass < 0.005) {
          smoothBass = 0;
          document.documentElement.style.setProperty("--viz-bass", "0");
          const npC = $("#np-viz-canvas");
          if (npC) npC.getContext("2d")?.clearRect(0, 0, npC.width, npC.height);
          const fC = $("#focus-viz-canvas");
          if (fC) fC.getContext("2d")?.clearRect(0, 0, fC.width, fC.height);
          vizRaf = null;
          return;
        }
      } else {
        const rawBass = player.dsp.getBassEnergy();
        smoothBass = smoothBass * 0.65 + rawBass * 0.35;
        if (mode === "glow" || mode === "both") {
          document.documentElement.style.setProperty("--viz-bass", smoothBass.toFixed(3));
        } else {
          document.documentElement.style.setProperty("--viz-bass", "0");
        }
        if (mode === "bars" || mode === "both") {
          if (appState.focusLyricsOpen) {
            const fCanvas = $("#focus-viz-canvas");
            if (fCanvas) drawVizCanvas(fCanvas, player.dsp.getFrequencyBars(64), 0.72);
          } else if (appState.view === "nowplaying" && !appState.miniPlayerOpen) {
            const npCanvas = $("#np-viz-canvas");
            if (npCanvas) drawVizCanvas(npCanvas, player.dsp.getFrequencyBars(34), 0.9);
          }
        }
      }
      vizRaf = requestAnimationFrame(tick);
    };
    vizRaf = requestAnimationFrame(tick);
  }

  /* ========================================================================
     3. SLEEP TIMER (15/30/45/60p, Custom, End of Track + Smooth Fade-Out)
     ======================================================================== */
  const sleepState = {
    mode: "off", // off | timed | end_of_track
    endAt: 0,
    interval: null,
  };

  window.__isSleepEndOfTrackArmed = () => sleepState.mode === "end_of_track";
  window.__consumeSleepEndOfTrack = () => {
    if (sleepState.mode !== "end_of_track") return false;
    cancelSleepTimer(false);
    toast("🌙 Hẹn giờ tắt nhạc: Đã dừng sau khi hết bài");
    return true;
  };

  function updateSleepBadge() {
    const btn = $("#btn-sleep");
    const badge = $("#sleep-badge");
    if (!btn || !badge) return;
    if (sleepState.mode === "off") {
      btn.classList.remove("sleep-on");
      badge.style.display = "none";
      badge.textContent = "";
      return;
    }
    btn.classList.add("sleep-on");
    badge.style.display = "inline";
    if (sleepState.mode === "end_of_track") {
      badge.textContent = "Hết bài";
    } else {
      const rem = Math.max(0, Math.ceil((sleepState.endAt - Date.now()) / 1000));
      badge.textContent = fmtTime(rem);
    }
  }

  function cancelSleepTimer(notify = true) {
    sleepState.mode = "off";
    sleepState.endAt = 0;
    if (sleepState.interval) {
      clearInterval(sleepState.interval);
      sleepState.interval = null;
    }
    player.dsp.resetSleepFade();
    updateSleepBadge();
    if (notify) toast("Đã hủy hẹn giờ tắt nhạc");
  }

  function startSleepMinutes(minutes) {
    const m = Math.max(1, Math.min(480, Number(minutes) || 15));
    cancelSleepTimer(false);
    sleepState.mode = "timed";
    sleepState.endAt = Date.now() + m * 60 * 1000;
    updateSleepBadge();
    toast(`🌙 Đã hẹn giờ tắt nhạc sau ${m} phút`);

    sleepState.interval = setInterval(() => {
      const remSec = (sleepState.endAt - Date.now()) / 1000;
      if (remSec <= 8 && remSec > 0) {
        // Gentle 8-second fade-out before stopping
        player.dsp.setSleepFadeRatio(Math.max(0.02, remSec / 8));
      }
      if (remSec <= 0) {
        clearInterval(sleepState.interval);
        sleepState.interval = null;
        sleepState.mode = "off";
        sleepState.endAt = 0;
        player.isPlayingIntent = false;
        player.active.pause();
        player.standby.pause();
        setTimeout(() => player.dsp.resetSleepFade(), 250);
        updateTransportUI();
        updateSleepBadge();
        toast("🌙 Hẹn giờ tắt nhạc đã êm ái dừng phát");
        return;
      }
      updateSleepBadge();
    }, 500);
  }

  function startSleepEndOfTrack() {
    cancelSleepTimer(false);
    sleepState.mode = "end_of_track";
    updateSleepBadge();
    toast("🌙 Nhạc sẽ tự dừng sau khi hết bài hiện tại");
  }

  function renderSleepPopover() {
    const pop = $("#sleep-popover");
    if (!pop) return;
    pop.innerHTML = `
      <div class="sleep-pop-title">
        <span>🌙 Hẹn giờ tắt nhạc</span>
        ${sleepState.mode !== "off" ? `<button class="chip-btn danger-subtle" id="sleep-cancel-btn">Hủy</button>` : ""}
      </div>
      <div class="sleep-grid">
        ${[15, 30, 45, 60].map((m) => `<button class="sleep-opt-btn" data-sleep-min="${m}">${m} phút</button>`).join("")}
        <button class="sleep-opt-btn full ${sleepState.mode === "end_of_track" ? "active" : ""}" id="sleep-eot-btn">Hết bài hiện tại</button>
      </div>
      <div class="sleep-custom-row">
        <input id="sleep-custom-min" type="number" min="1" max="360" placeholder="Phút tùy chỉnh..." />
        <button class="chip-btn" id="sleep-custom-go">Đặt</button>
      </div>
    `;
    pop.querySelector("#sleep-cancel-btn")?.addEventListener("click", (e) => {
      e.stopPropagation();
      cancelSleepTimer(true);
      pop.style.display = "none";
    });
    pop.querySelectorAll("[data-sleep-min]").forEach((b) => {
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        startSleepMinutes(Number(b.dataset.sleepMin));
        pop.style.display = "none";
      });
    });
    pop.querySelector("#sleep-eot-btn")?.addEventListener("click", (e) => {
      e.stopPropagation();
      startSleepEndOfTrack();
      pop.style.display = "none";
    });
    pop.querySelector("#sleep-custom-go")?.addEventListener("click", (e) => {
      e.stopPropagation();
      const v = Number(pop.querySelector("#sleep-custom-min")?.value);
      if (v >= 1) {
        startSleepMinutes(v);
        pop.style.display = "none";
      }
    });
  }

  /* ========================================================================
     4. BILINGUAL LYRICS (Tiếng Việt / Romaji-Pinyin / English)
     ======================================================================== */
  async function loadBilingualLyrics(trackId) {
    const mode = appState.lyricsBilingual || "off";
    if (mode === "off") {
      appState.lyricsSubLines = [];
      appState.lyricsSubLoading = false;
      return;
    }
    const synced = appState.lyricsData?.synced || [];
    if (!synced.length) return;
    const myTrack = trackId || appState.lyricsTrackId;
    appState.lyricsSubLoading = true;
    if (appState.view === "nowplaying") renderLyricsPanel();
    syncFocusLyricsView();

    try {
      const res = await api("/api/lyrics/translate", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          trackId: myTrack || "",
          lines: synced.map((l) => l.text || ""),
          mode,
        }),
      });
      if (appState.lyricsTrackId !== myTrack || appState.lyricsBilingual !== mode) return;
      appState.lyricsSubLines = res.items || [];
      appState.lyricsSubLoading = false;
      if (appState.view === "nowplaying") renderLyricsPanel();
      syncFocusLyricsView();
    } catch {
      appState.lyricsSubLoading = false;
      if (appState.view === "nowplaying") renderLyricsPanel();
      syncFocusLyricsView();
    }
  }
  window.__loadBilingualLyrics = loadBilingualLyrics;

  function toggleBilingualMenu(popSelector) {
    const pop = $(popSelector);
    if (!pop) return;
    const isOpen = pop.style.display !== "none";
    $$(".bilingual-pop").forEach((p) => { p.style.display = "none"; });
    if (isOpen) return;

    const cur = appState.lyricsBilingual || "off";
    const opts = [
      ["off", "Tắt song ngữ"],
      ["vi", "Dịch Tiếng Việt"],
      ["roman", "Phiên âm (Romaji / Pinyin / Hàn)"],
      ["en", "Translate English"],
    ];
    pop.innerHTML = opts.map(([k, lbl]) => `
      <button class="bi-opt ${cur === k ? "active" : ""}" data-bi="${k}">
        <span>${lbl}</span>${cur === k ? "<span>✓</span>" : ""}
      </button>`).join("");
    pop.style.display = "flex";

    pop.querySelectorAll(".bi-opt").forEach((b) => {
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        const nextMode = b.dataset.bi;
        appState.lyricsBilingual = nextMode;
        appState.lyricsSubLines = [];
        pop.style.display = "none";
        scheduleSaveState();
        if (nextMode !== "off") {
          loadBilingualLyrics(appState.lyricsTrackId);
        }
        if (appState.view === "nowplaying") renderNowPlayingView();
        syncFocusLyricsView();
      });
    });
  }
  window.__toggleBilingualMenu = toggleBilingualMenu;

  /* ========================================================================
     5. FULLSCREEN FOCUS LYRICS (APPLE MUSIC STYLE)
     ======================================================================== */
  function syncFocusLyricsView() {
    const ov = $("#focus-lyrics-overlay");
    if (!ov || !appState.focusLyricsOpen) return;
    const tr = appState.queue[appState.currentIndex];
    if (!tr) return;

    const imgUrl = tr.thumbnail || ytFallbackThumb(tr);
    const bg = $("#focus-bg-blur");
    if (bg) bg.style.backgroundImage = imgUrl ? `url("${imgUrl}")` : "none";
    const img = $("#focus-cover-img");
    if (img) setImgWithFallback(img, tr);
    $("#focus-title").textContent = tr.title || "Unknown";
    $("#focus-artist").textContent = tr.artist || "Unknown";

    const biBtn = $("#focus-btn-bilingual");
    if (biBtn) {
      const m = appState.lyricsBilingual;
      biBtn.classList.toggle("active", !!(m && m !== "off"));
      biBtn.title = `Song ngữ: ${m === "vi" ? "Tiếng Việt" : m === "roman" ? "Phiên âm" : m === "en" ? "English" : "Tắt"}`;
    }

    const box = $("#focus-lyrics-box");
    const ld = appState.lyricsData;
    const subs = appState.lyricsBilingual !== "off" ? (appState.lyricsSubLines || []) : [];
    if (ld.loading) {
      box.innerHTML = `<div class="lyrics-empty" style="color:rgba(255,255,255,0.65)">Đang tải lời bài hát...</div>`;
    } else if (ld.synced && ld.synced.length) {
      box.innerHTML = ld.synced.map((ln, i) => {
        const sub = subs[i] && subs[i].trim() && subs[i].trim().toLowerCase() !== (ln.text || "").trim().toLowerCase()
          ? `<span class="lyric-sub">${esc(subs[i])}</span>` : "";
        return `<div class="lyric-line ${i === appState.activeLyricIdx ? "active" : i < appState.activeLyricIdx ? "past" : ""}" data-t="${ln.time}">${esc(ln.text || "♪")}${sub}</div>`;
      }).join("");
      box.querySelectorAll(".lyric-line").forEach((el) => {
        el.addEventListener("click", () => {
          const target = Math.max(0, parseFloat(el.dataset.t) - (appState.lyricsData.offset || 0));
          player.seekTo(target);
        });
      });
      if (appState.activeLyricIdx >= 0) {
        const activeEl = box.querySelectorAll(".lyric-line")[appState.activeLyricIdx];
        if (activeEl) activeEl.scrollIntoView({ behavior: "smooth", block: "center" });
      }
    } else if (ld.plain) {
      box.innerHTML = `<div class="lyrics-plain" style="font-size:21px;color:rgba(255,255,255,0.88);max-width:680px">${esc(ld.plain)}</div>`;
    } else {
      box.innerHTML = `<div class="lyrics-empty" style="color:rgba(255,255,255,0.55)">Chưa có lời đồng bộ cho bài hát này</div>`;
    }
  }
  window.__syncFocusLyricsView = syncFocusLyricsView;

  function toggleFocusLyrics(force) {
    const ov = $("#focus-lyrics-overlay");
    if (!ov) return;
    const next = typeof force === "boolean" ? force : !appState.focusLyricsOpen;
    if (next && !appState.queue[appState.currentIndex]) {
      toast("Hãy chọn một bài hát trước khi mở Focus Lyrics");
      return;
    }
    appState.focusLyricsOpen = next;
    ov.style.display = next ? "flex" : "none";
    if (next) {
      syncFocusLyricsView();
      syncFocusTransportUI(!player.active.paused && !player.active.ended);
    }
  }
  window.__toggleFocusLyrics = toggleFocusLyrics;

  function syncFocusTransportUI(isPlaying) {
    const fp = $("#focus-icon-play"), fpa = $("#focus-icon-pause");
    if (fp && fpa) {
      fp.style.display = isPlaying ? "none" : "block";
      fpa.style.display = isPlaying ? "block" : "none";
    }
    const mp = $("#mini-icon-play"), mpa = $("#mini-icon-pause");
    if (mp && mpa) {
      mp.style.display = isPlaying ? "none" : "block";
      mpa.style.display = isPlaying ? "block" : "none";
    }
  }

  /* ========================================================================
     6. COMPACT ALWAYS-ON-TOP MINI-PLAYER & SYSTEM TRAY
     ======================================================================== */
  async function toggleMiniPlayer(force) {
    const next = typeof force === "boolean" ? force : !appState.miniPlayerOpen;
    appState.miniPlayerOpen = next;
    document.body.classList.toggle("mini-player-mode", next);
    $("#btn-mini-toggle")?.classList.toggle("active", next);
    if (next) {
      appState.focusLyricsOpen = false;
      const ov = $("#focus-lyrics-overlay");
      if (ov) ov.style.display = "none";
      syncMiniPlayerInfo();
    }
    if (window.pywebview?.api?.set_mini_player) {
      try { await window.pywebview.api.set_mini_player(next); } catch {}
    }
  }
  window.__toggleMiniPlayer = toggleMiniPlayer;

  function syncMiniPlayerInfo() {
    const tr = appState.queue[appState.currentIndex];
    const titleEl = $("#mini-shell-title");
    if (!titleEl) return;
    if (!tr) {
      titleEl.textContent = "Chưa phát bài nào";
      $("#mini-shell-artist").textContent = "Spotube Vibe";
      $("#mini-shell-lyric").textContent = "♪ Chọn bài hát để bắt đầu";
      return;
    }
    titleEl.textContent = tr.title || "Unknown";
    $("#mini-shell-artist").textContent = tr.artist || "Unknown";
    const imgUrl = tr.thumbnail || ytFallbackThumb(tr);
    const bg = $("#mini-shell-bg");
    if (bg) bg.style.backgroundImage = imgUrl ? `url("${imgUrl}")` : "none";
    const art = $("#mini-shell-art");
    if (art) setImgWithFallback(art, tr);
    syncMiniPlayerLyric(appState.activeLyricIdx);
  }

  function syncMiniPlayerLyric(idx) {
    const el = $("#mini-shell-lyric");
    if (!el) return;
    const lines = appState.lyricsData?.synced || [];
    if (lines.length && idx >= 0 && lines[idx]) {
      el.textContent = `♪ ${lines[idx].text}`;
    } else if (lines.length) {
      el.textContent = `♪ ${lines[0].text}`;
    } else {
      const tr = appState.queue[appState.currentIndex];
      el.textContent = tr ? `♪ ${tr.artist || "Spotube Vibe"}` : "♪ Spotube Vibe";
    }
  }

  window.__spotubeTrayAction = (action) => {
    if (action === "toggle_play") player.togglePlay();
    else if (action === "next") player.next(true);
    else if (action === "prev") player.prev();
    else if (action === "toggle_mini") toggleMiniPlayer();
  };

  /* ========================================================================
     7. GLOBAL RIGHT-CLICK CONTEXT MENU
     ======================================================================== */
  function hideContextMenu() {
    const m = $("#ctx-menu");
    if (m) m.style.display = "none";
  }

  function openTrackContextMenu(e, track, ctx = {}) {
    if (!track) return;
    e.preventDefault();
    e.stopPropagation();
    const menu = $("#ctx-menu");
    if (!menu) return;

    const isLocal = track.source === "local" || String(track.id).startsWith("local::");
    const liked = appState.likedIds.has(track.id);
    const ytUrl = !isLocal ? `https://music.youtube.com/watch?v=${encodeURIComponent(track.id)}` : "";

    const items = [
      { id: "play_now", label: "▶  Phát ngay" },
      { id: "play_next", label: "⏭  Phát kế tiếp" },
      { id: "add_end", label: "➕  Thêm vào cuối hàng đợi" },
      ...(!isLocal ? [{ id: "radio", label: "📻  Tạo Radio từ bài này" }] : []),
      { sep: true },
      { id: "add_pl", label: "📑  Thêm vào Playlist…" },
      ...(!isLocal ? [{ id: "like", label: liked ? "💔  Bỏ thích bài hát" : "❤️  Thích bài hát" }] : []),
      ...(!isLocal ? [{ id: "download", label: "⬇  Tải xuống (kèm Tag & Bìa)" }] : []),
      ...(!isLocal ? [
        { sep: true },
        { id: "copy_yt", label: "🔗  Copy link YouTube" },
        { id: "open_yt", label: "↗  Mở trên YouTube Music" },
      ] : []),
      ...(ctx.playlistId ? [{ sep: true }, { id: "rm_pl", label: "🗑  Xóa khỏi Playlist này", danger: true }] : []),
      ...(typeof ctx.queueIndex === "number" && ctx.queueIndex !== appState.currentIndex
        ? [{ sep: true }, { id: "rm_q", label: "✕  Xóa khỏi hàng đợi", danger: true }]
        : []),
    ];

    menu.innerHTML = `<div class="ctx-head">${esc(track.title)}</div>` + items.map((it) =>
      it.sep ? `<div class="ctx-sep"></div>` : `<button class="ctx-item ${it.danger ? "danger" : ""}" data-act="${it.id}">${it.label}</button>`
    ).join("");

    menu.style.display = "flex";
    const mw = menu.offsetWidth || 230;
    const mh = menu.offsetHeight || 280;
    const left = Math.min(e.clientX, window.innerWidth - mw - 12);
    const top = Math.min(e.clientY, window.innerHeight - mh - 12);
    menu.style.left = `${Math.max(8, left)}px`;
    menu.style.top = `${Math.max(8, top)}px`;

    menu.querySelectorAll(".ctx-item").forEach((btn) => {
      btn.addEventListener("click", async (ev) => {
        ev.stopPropagation();
        hideContextMenu();
        const act = btn.dataset.act;
        if (act === "play_now") {
          playSearchTrackHybrid(track);
        } else if (act === "play_next") {
          addTrackToQueue(track, true);
        } else if (act === "add_end") {
          addTrackToQueue(track, false);
        } else if (act === "radio") {
          toast(`Đang tạo Radio từ "${track.title}"...`);
          playSearchTrackHybrid(track);
        } else if (act === "add_pl") {
          openAddToPlaylistModal(track);
        } else if (act === "like") {
          const nextLiked = !appState.likedIds.has(track.id);
          if (nextLiked) appState.likedIds.add(track.id); else appState.likedIds.delete(track.id);
          updateLikeButton();
          fetch("/api/rate", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ id: track.id, liked: nextLiked }),
          }).catch(() => {});
          toast(nextLiked ? `Đã thích "${track.title}"` : `Đã bỏ thích "${track.title}"`);
        } else if (act === "download") {
          triggerDownload(track);
        } else if (act === "copy_yt") {
          try {
            await navigator.clipboard.writeText(ytUrl);
            toast("Đã copy link YouTube Music");
          } catch {
            toast(ytUrl);
          }
        } else if (act === "open_yt") {
          if (window.pywebview?.api?.open_external_url) window.pywebview.api.open_external_url(ytUrl);
          else window.open(ytUrl, "_blank");
        } else if (act === "rm_q") {
          const qi = ctx.queueIndex;
          appState.queue.splice(qi, 1);
          if (qi < appState.currentIndex) appState.currentIndex = Math.max(0, appState.currentIndex - 1);
          player.standbyTrackId = null;
          scheduleSaveState();
          renderQueueIfOpen();
          player.triggerUpcomingPrefetch();
          toast("Đã xóa khỏi hàng đợi");
        } else if (act === "rm_pl" && ctx.playlistId) {
          try {
            const res = await api(`/api/playlists/${encodeURIComponent(ctx.playlistId)}/tracks/remove`, {
              method: "POST",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({ trackId: track.id, setVideoId: track.setVideoId || "" }),
            });
            if (res.ok) {
              toast("Đã xóa bài khỏi playlist");
              renderCurrentView();
            } else {
              toast(res.error || "Không xóa được bài khỏi playlist");
            }
          } catch {
            toast("Lỗi khi xóa bài khỏi playlist");
          }
        }
      });
    });
  }
  window.__openTrackContextMenu = openTrackContextMenu;

  /* ========================================================================
     8. CREATE / EDIT PLAYLIST & ADD TO PLAYLIST MODALS (Local + YouTube Music)
     ======================================================================== */
  function closeAppModal() {
    const b = $("#app-modal-backdrop");
    if (b) b.style.display = "none";
  }

  function openCreatePlaylistModal(onCreated = null) {
    const backdrop = $("#app-modal-backdrop");
    const card = $("#app-modal");
    if (!backdrop || !card) return;
    card.innerHTML = `
      <div class="modal-header">
        <h3>Tạo Playlist mới</h3>
        <button class="icon-btn subtle" id="appm-close">✕</button>
      </div>
      <div class="modal-field">
        <label>Tên Playlist</label>
        <input id="pl-create-title" class="modal-input" type="text" placeholder="Ví dụ: Chill đêm khuya, Nhạc Nhật yêu thích..." />
      </div>
      <div class="modal-field">
        <label>Mô tả (tùy chọn)</label>
        <input id="pl-create-desc" class="modal-input" type="text" placeholder="Ghi chú ngắn cho playlist..." />
      </div>
      <div class="setting-row">
        <div>
          <div style="font-size:13px;font-weight:600">Đồng bộ lên YouTube Music</div>
          <div class="setting-desc">${appState.authenticated ? "Tạo trực tiếp trên tài khoản YouTube Music của bạn (Riêng tư)" : "Cần đăng nhập YouTube Music để đồng bộ đám mây"}</div>
        </div>
        <label class="switch"><input type="checkbox" id="pl-create-ytm" ${appState.authenticated ? "" : "disabled"} /><span class="switch-slider"></span></label>
      </div>
      <div style="display:flex;justify-content:flex-end;gap:8px">
        <button class="secondary-btn" id="appm-cancel">Hủy</button>
        <button class="primary-btn" id="pl-create-save">Tạo Playlist</button>
      </div>
    `;
    backdrop.style.display = "flex";
    card.querySelector("#appm-close").addEventListener("click", closeAppModal);
    card.querySelector("#appm-cancel").addEventListener("click", closeAppModal);
    const inp = card.querySelector("#pl-create-title");
    inp.focus();

    const submit = async () => {
      const title = inp.value.trim();
      const description = card.querySelector("#pl-create-desc").value.trim();
      const syncYtm = !!card.querySelector("#pl-create-ytm").checked;
      if (!title) { toast("Vui lòng nhập tên playlist"); return; }
      const btn = card.querySelector("#pl-create-save");
      btn.disabled = true;
      btn.textContent = "Đang tạo...";
      try {
        const res = await api("/api/playlists/create", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ title, description, syncYtm, privacy: "PRIVATE" }),
        });
        if (!res.ok) {
          toast(res.error || "Tạo playlist thất bại");
          btn.disabled = false;
          btn.textContent = "Tạo Playlist";
          return;
        }
        closeAppModal();
        toast(`Đã tạo playlist "${title}" (${syncYtm ? "YouTube Music" : "Local"})`);
        if (onCreated) onCreated(res);
        else if (appState.view === "playlists") renderLibraryGrid("playlists", "Playlists");
      } catch {
        toast("Không tạo được playlist");
        btn.disabled = false;
        btn.textContent = "Tạo Playlist";
      }
    };
    card.querySelector("#pl-create-save").addEventListener("click", submit);
    inp.addEventListener("keydown", (e) => { if (e.key === "Enter") submit(); });
  }
  window.__openCreatePlaylistModal = openCreatePlaylistModal;

  function openEditPlaylistModal(col) {
    const backdrop = $("#app-modal-backdrop");
    const card = $("#app-modal");
    if (!backdrop || !card || !col) return;
    card.innerHTML = `
      <div class="modal-header">
        <h3>Chỉnh sửa Playlist</h3>
        <button class="icon-btn subtle" id="appm-close">✕</button>
      </div>
      <div class="modal-field">
        <label>Tên Playlist</label>
        <input id="pl-edit-title" class="modal-input" type="text" value="${esc(col.title || "")}" />
      </div>
      <div class="modal-field">
        <label>Mô tả</label>
        <input id="pl-edit-desc" class="modal-input" type="text" value="${esc(col.description || "")}" />
      </div>
      <div style="display:flex;justify-content:flex-end;gap:8px">
        <button class="secondary-btn" id="appm-cancel">Hủy</button>
        <button class="primary-btn" id="pl-edit-save">Lưu thay đổi</button>
      </div>
    `;
    backdrop.style.display = "flex";
    card.querySelector("#appm-close").addEventListener("click", closeAppModal);
    card.querySelector("#appm-cancel").addEventListener("click", closeAppModal);
    card.querySelector("#pl-edit-save").addEventListener("click", async () => {
      const title = card.querySelector("#pl-edit-title").value.trim();
      const description = card.querySelector("#pl-edit-desc").value.trim();
      if (!title) return;
      try {
        const res = await api(`/api/playlists/${encodeURIComponent(col.id)}`, {
          method: "PATCH",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ title, description }),
        });
        if (res.ok) {
          closeAppModal();
          toast("Đã cập nhật playlist");
          renderCurrentView();
        } else {
          toast(res.error || "Cập nhật thất bại");
        }
      } catch {
        toast("Không cập nhật được playlist");
      }
    });
  }
  window.__openEditPlaylistModal = openEditPlaylistModal;

  async function openAddToPlaylistModal(track) {
    const backdrop = $("#app-modal-backdrop");
    const card = $("#app-modal");
    if (!backdrop || !card || !track) return;
    card.innerHTML = `
      <div class="modal-header">
        <div>
          <h3>Thêm vào Playlist</h3>
          <div class="setting-desc">${esc(track.title)} — ${esc(track.artist)}</div>
        </div>
        <button class="icon-btn subtle" id="appm-close">✕</button>
      </div>
      <div id="pl-pick-host" class="pl-pick-list"><div class="setting-desc">Đang tải danh sách playlist...</div></div>
      <div style="display:flex;justify-content:space-between;align-items:center">
        <button class="secondary-btn" id="pl-pick-new">+ Tạo Playlist mới</button>
        <button class="secondary-btn" id="appm-cancel">Đóng</button>
      </div>
    `;
    backdrop.style.display = "flex";
    card.querySelector("#appm-close").addEventListener("click", closeAppModal);
    card.querySelector("#appm-cancel").addEventListener("click", closeAppModal);
    card.querySelector("#pl-pick-new").addEventListener("click", () => {
      openCreatePlaylistModal(async (created) => {
        if (created?.id) {
          await api(`/api/playlists/${encodeURIComponent(created.id)}/tracks`, {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ track }),
          }).catch(() => {});
          toast(`Đã thêm "${track.title}" vào "${created.title}"`);
        }
      });
    });

    try {
      const data = await api("/api/library/playlists");
      const items = (data.items || []).filter((p) => p.id !== "LM");
      const host = card.querySelector("#pl-pick-host");
      if (!items.length) {
        host.innerHTML = `<div class="setting-desc">Chưa có playlist nào. Bấm "+ Tạo Playlist mới" bên dưới nhé.</div>`;
        return;
      }
      host.innerHTML = items.map((p) => `
        <button class="pl-pick-item" data-pid="${esc(p.id)}" data-ptitle="${esc(p.title)}">
          <div>
            <div style="font-weight:600;font-size:13.5px">${esc(p.title)}</div>
            <div class="setting-desc">${esc(p.subtitle || "")}</div>
          </div>
          <span class="pl-badge ${p.isLocal ? "local" : "ytm"}">${p.isLocal ? "Local" : "YTM"}</span>
        </button>`).join("");
      host.querySelectorAll(".pl-pick-item").forEach((btn) => {
        btn.addEventListener("click", async () => {
          const pid = btn.dataset.pid;
          const ptitle = btn.dataset.ptitle;
          try {
            const res = await api(`/api/playlists/${encodeURIComponent(pid)}/tracks`, {
              method: "POST",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({ track }),
            });
            closeAppModal();
            if (res.ok) toast(`Đã thêm "${track.title}" vào "${ptitle}"`);
            else toast(res.error || "Không thêm được vào playlist");
          } catch {
            toast("Lỗi khi thêm bài vào playlist");
          }
        });
      });
    } catch {
      card.querySelector("#pl-pick-host").innerHTML = `<div class="setting-desc">Không tải được danh sách playlist.</div>`;
    }
  }
  window.__openAddToPlaylistModal = openAddToPlaylistModal;

  /* ========================================================================
     9. RECENTLY PLAYED VIEW & TRACKING
     ======================================================================== */
  function recordRecentTrack(track) {
    if (!track || !track.id) return;
    const clean = {
      id: track.id,
      title: track.title || "Unknown",
      artist: track.artist || "Unknown",
      album: track.album || "",
      duration: Number(track.duration || 0),
      thumbnail: track.thumbnail || ytFallbackThumb(track),
      source: track.source || "ytm",
      playedAt: Date.now(),
    };
    if (track.path) clean.path = track.path;
    const prev = (appState.recentTracks || []).filter((t) => t.id !== clean.id);
    appState.recentTracks = [clean, ...prev].slice(0, 50);
  }

  function renderRecentView() {
    const stage = $("#main-stage");
    const tracks = appState.recentTracks || [];
    stage.innerHTML = `
      <div class="view-header">
        <div>
          <h1 class="view-title">Nghe gần đây</h1>
          <p class="view-subtitle">${tracks.length} bài hát bạn đã phát gần đây</p>
        </div>
        <div style="display:flex;gap:8px">
          ${tracks.length ? `<button class="primary-btn" id="btn-recent-play-all">▶ Phát tất cả</button><button class="secondary-btn" id="btn-recent-clear">Xóa lịch sử</button>` : ""}
        </div>
      </div>
      <div id="recent-tracks-list"></div>
    `;
    $("#btn-recent-play-all")?.addEventListener("click", () => playTracksList(tracks, 0));
    $("#btn-recent-clear")?.addEventListener("click", () => {
      appState.recentTracks = [];
      scheduleSaveState();
      renderRecentView();
      toast("Đã xóa lịch sử nghe gần đây");
    });
    if (tracks.length) renderTrackTable($("#recent-tracks-list"), tracks);
    else $("#recent-tracks-list").innerHTML = `<div class="empty-state">Chưa có lịch sử nghe gần đây. Phát một bài hát để bắt đầu lưu lại nhé!</div>`;
  }
  window.__renderRecentView = renderRecentView;

  /* ========================================================================
     10. ENHANCED DOWNLOADS, BATCH PLAYLIST DOWNLOAD & SMART OFFLINE MODE
     ======================================================================== */
  let dlPollTimer = null;

  function setOfflineMode(enabled, persist = true) {
    appState.desktop.offlineMode = !!enabled;
    const pill = $("#offline-pill");
    if (pill) pill.style.display = enabled ? "inline-flex" : "none";
    const chk = $("#set-offline-mode");
    if (chk) chk.checked = !!enabled;
    if (persist) {
      scheduleSaveState();
      toast(enabled ? "Đã bật Chế độ Offline — chỉ phát nhạc đã cache/tải về" : "Đã tắt Chế độ Offline");
    }
  }
  window.__setOfflineMode = setOfflineMode;

  async function startBatchDownload(name, tracks) {
    const remote = (tracks || []).filter((t) => t && t.id && t.source !== "local" && !String(t.id).startsWith("local::"));
    if (!remote.length) {
      toast("Danh sách không có bài trực tuyến nào để tải");
      return;
    }
    try {
      const res = await api("/api/download/batch", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name, tracks: remote }),
      });
      if (res.ok) {
        toast(`⬇ Bắt đầu tải ${remote.length} bài ("${name}") kèm tag & bìa album!`, 3600);
        appState.downloadsTab = "downloads";
        navigate("downloads");
      }
    } catch {
      toast("Không khởi động được tải hàng loạt");
    }
  }
  window.__startBatchDownload = startBatchDownload;

  async function renderDownloadsEnhancedView() {
    const stage = $("#main-stage");
    if (dlPollTimer) { clearTimeout(dlPollTimer); dlPollTimer = null; }

    const tab = appState.downloadsTab || "downloads";
    stage.innerHTML = `
      <div class="view-header">
        <div>
          <h1 class="view-title">Downloads &amp; Offline</h1>
          <p class="view-subtitle">Tải cả playlist kèm tag/cover &amp; phát lại toàn bộ nhạc đã cache không cần mạng</p>
        </div>
        <div style="display:flex;gap:8px;align-items:center">
          <div class="segmented">
            <button class="seg-btn ${tab === "downloads" ? "active" : ""}" data-dltab="downloads">Đã tải về</button>
            <button class="seg-btn ${tab === "offline" ? "active" : ""}" data-dltab="offline">Cache phát Offline</button>
          </div>
          <button class="secondary-btn" id="btn-open-dl-folder">Mở thư mục</button>
        </div>
      </div>
      <div id="dl-jobs-root" class="dl-jobs-box"></div>
      <div id="dl-tab-body"><div class="empty-state">Đang tải danh sách...</div></div>
    `;

    $$(".seg-btn[data-dltab]").forEach((b) => {
      b.addEventListener("click", () => {
        appState.downloadsTab = b.dataset.dltab;
        renderDownloadsEnhancedView();
      });
    });
    $("#btn-open-dl-folder")?.addEventListener("click", () => {
      if (window.pywebview?.api?.open_downloads_folder) window.pywebview.api.open_downloads_folder();
    });

    if (tab === "offline") {
      try {
        const data = await api("/api/offline/tracks");
        const tracks = data.tracks || [];
        const body = $("#dl-tab-body");
        if (!body || appState.view !== "downloads") return;
        body.innerHTML = `
          <div class="setting-panel" style="margin-bottom:16px">
            <div class="setting-row">
              <div>
                <div><strong>${tracks.length} bài hát sẵn sàng phát Offline (${data.cache?.sizeMb || 0} MB)</strong></div>
                <div class="setting-desc">Phát trực tiếp từ <code>data/music_cache</code> ngay cả khi ngắt mạng hoàn toàn</div>
              </div>
              <div style="display:flex;gap:12px;align-items:center;flex-shrink:0">
                <label style="display:inline-flex;align-items:center;gap:8px;font-size:12.5px;color:var(--text-secondary);cursor:pointer">
                  <span>Chế độ Offline</span>
                  <span class="switch"><input type="checkbox" id="dl-offline-toggle" ${appState.desktop.offlineMode ? "checked" : ""} /><span class="switch-slider"></span></span>
                </label>
                ${tracks.length ? `<button class="primary-btn" id="btn-play-all-offline">▶ Phát tất cả Offline</button>` : ""}
              </div>
            </div>
          </div>
          <div id="offline-tracks-table"></div>
        `;
        $("#dl-offline-toggle")?.addEventListener("change", (e) => setOfflineMode(e.target.checked));
        $("#btn-play-all-offline")?.addEventListener("click", () => {
          tracks.forEach((t) => { appState.prefetchStatuses[t.id] = "ready"; });
          playTracksList(tracks, 0);
        });
        if (tracks.length) renderTrackTable($("#offline-tracks-table"), tracks);
        else $("#offline-tracks-table").innerHTML = `<div class="empty-state">Chưa có bài hát nào trong bộ nhớ cache offline.</div>`;
      } catch {
        $("#dl-tab-body").innerHTML = `<div class="empty-state">Không đọc được danh sách cache offline.</div>`;
      }
      return;
    }

    try {
      const data = await api("/api/downloads");
      if (appState.view !== "downloads" || appState.downloadsTab !== "downloads") return;
      renderDownloadJobs(data.jobs || []);
      const tracks = data.tracks || [];
      const body = $("#dl-tab-body");
      if (tracks.length) renderTrackTable(body, tracks);
      else body.innerHTML = `<div class="empty-state">Chưa tải bài hát nào. Bấm nút ⬇ Tải về hoặc "⬇ Tải cả danh sách" trong bất kỳ Playlist nào!</div>`;
    } catch {
      $("#dl-tab-body").innerHTML = `<div class="empty-state">Không đọc được thư mục Downloads.</div>`;
    }
  }
  window.__renderDownloadsEnhancedView = renderDownloadsEnhancedView;

  function renderDownloadJobs(jobs) {
    const host = $("#dl-jobs-root");
    if (!host) return;
    const active = jobs.filter((j) => j.status === "running" || (Date.now() / 1000 - (j.finishedAt || 0) < 120));
    if (!active.length) {
      host.innerHTML = "";
      return;
    }
    host.innerHTML = active.map((j) => {
      const pct = j.total > 0 ? Math.round((j.done / j.total) * 100) : 100;
      const statusTxt = j.status === "running"
        ? `Đang tải (${j.done}/${j.total}): ${j.currentTitle || "..."}`
        : j.status === "cancelled"
        ? `Đã hủy (${j.done}/${j.total})`
        : `✓ Hoàn tất ${j.done - j.failed}/${j.total} bài${j.failed ? ` (${j.failed} lỗi)` : ""}`;
      return `
        <div class="dl-job-card">
          <div class="dl-job-head">
            <div><strong>⬇ ${esc(j.name)}</strong> <span class="muted-mono" style="margin-left:8px">${pct}%</span></div>
            <div style="display:flex;gap:8px;align-items:center">
              <span class="setting-desc">${esc(statusTxt)}</span>
              ${j.status === "running" ? `<button class="chip-btn danger-subtle" data-cancel-job="${esc(j.id)}">Dừng</button>` : ""}
            </div>
          </div>
          <div class="dl-job-bar"><div class="dl-job-fill" style="width:${pct}%"></div></div>
        </div>`;
    }).join("");

    host.querySelectorAll("[data-cancel-job]").forEach((b) => {
      b.addEventListener("click", async () => {
        await api(`/api/download/jobs/${encodeURIComponent(b.dataset.cancelJob)}/cancel`, { method: "POST" }).catch(() => {});
        renderDownloadsEnhancedView();
      });
    });

    if (active.some((j) => j.status === "running") && appState.view === "downloads") {
      dlPollTimer = setTimeout(async () => {
        try {
          const r = await api("/api/downloads");
          if (appState.view !== "downloads" || appState.downloadsTab !== "downloads") return;
          renderDownloadJobs(r.jobs || []);
          const body = $("#dl-tab-body");
          if (body && (r.tracks || []).length) renderTrackTable(body, r.tracks);
        } catch {}
      }, 1500);
    }
  }

  /* ========================================================================
     11. MINI WRAPPED — LOCAL LISTENING STATS
     ======================================================================== */
  const listenTracker = {
    track: null,
    accumSec: 0,
    lastTickMs: 0,
  };

  function flushListeningStats(completed = false) {
    if (!listenTracker.track || listenTracker.accumSec < 8) {
      listenTracker.accumSec = 0;
      listenTracker.lastTickMs = 0;
      return;
    }
    const payload = {
      track: listenTracker.track,
      listenedSec: Math.round(listenTracker.accumSec * 10) / 10,
      completed: !!completed,
    };
    listenTracker.accumSec = 0;
    listenTracker.lastTickMs = 0;
    fetch("/api/stats/record", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    }).catch(() => {});
  }
  window.__flushListeningStats = flushListeningStats;

  async function renderStatsView() {
    const stage = $("#main-stage");
    const period = appState.statsPeriod || "week";
    stage.innerHTML = `<div class="view-header"><div><h1 class="view-title">Thống kê nghe nhạc</h1><p class="view-subtitle">Đang tổng hợp Mini Wrapped cục bộ...</p></div></div>`;

    try {
      const s = await api(`/api/stats/summary?period=${encodeURIComponent(period)}`);
      if (appState.view !== "stats") return;

      const maxMin = Math.max(1, ...(s.dailyActivity || []).map((d) => Number(d.minutes || 0)));
      const timeDisplay = s.totalHours >= 1 ? `${s.totalHours.toFixed(1)} giờ` : `${Math.round(s.totalMinutes || 0)} phút`;
      const peakStr = s.peakHour !== null && s.peakHour !== undefined
        ? `${String(s.peakHour).padStart(2, "0")}:00 – ${String((s.peakHour + 1) % 24).padStart(2, "0")}:00`
        : "--:--";

      stage.innerHTML = `
        <div class="view-header">
          <div>
            <h1 class="view-title">Mini Wrapped</h1>
            <p class="view-subtitle">Nhật ký nghe nhạc cục bộ siêu nhẹ • hoàn toàn riêng tư trên máy bạn</p>
          </div>
          <div style="display:flex;gap:8px;align-items:center">
            <div class="segmented">
              ${[["week", "7 ngày"], ["month", "30 ngày"], ["all", "Tất cả"]].map(([k, lbl]) =>
                `<button class="seg-btn ${period === k ? "active" : ""}" data-speriod="${k}">${lbl}</button>`
              ).join("")}
            </div>
            ${s.totalPlays > 0 ? `<button class="secondary-btn" id="btn-stats-clear">Xóa log</button>` : ""}
          </div>
        </div>

        <div class="stats-kpi-grid">
          <div class="stat-kpi-card">
            <span class="stat-kpi-label">Thời gian nghe</span>
            <span class="stat-kpi-value">${timeDisplay}</span>
            <span class="stat-kpi-sub">${Math.round(s.totalMinutes || 0)} phút tổng cộng</span>
          </div>
          <div class="stat-kpi-card">
            <span class="stat-kpi-label">Lượt phát</span>
            <span class="stat-kpi-value">${s.totalPlays || 0}</span>
            <span class="stat-kpi-sub">${s.uniqueTracks || 0} bài • ${s.uniqueArtists || 0} nghệ sĩ</span>
          </div>
          <div class="stat-kpi-card">
            <span class="stat-kpi-label">Chuỗi nghe liên tiếp</span>
            <span class="stat-kpi-value">${s.streakDays || 0} ngày</span>
            <span class="stat-kpi-sub">Duy trì thói quen âm nhạc</span>
          </div>
          <div class="stat-kpi-card">
            <span class="stat-kpi-label">Khung giờ yêu thích</span>
            <span class="stat-kpi-value" style="font-size:22px">${peakStr}</span>
            <span class="stat-kpi-sub">Nghe nhiều nhất trong ngày</span>
          </div>
        </div>

        <div class="stats-chart-card">
          <div style="display:flex;justify-content:space-between;align-items:center">
            <h3 style="font-size:15px;font-weight:700">Hoạt động nghe theo ngày (phút)</h3>
            <span class="muted-mono">${period === "week" ? "7 ngày gần nhất" : "14 ngày gần nhất"}</span>
          </div>
          <div class="stats-bars">
            ${(s.dailyActivity || []).map((d) => {
              const hPct = Math.max(4, Math.round((Number(d.minutes || 0) / maxMin) * 100));
              return `
                <div class="stats-bar-col" title="${d.date}: ${d.minutes} phút">
                  <span class="stats-bar-val">${d.minutes > 0 ? Math.round(d.minutes) : ""}</span>
                  <div class="stats-bar-fill" style="height:${d.minutes > 0 ? hPct : 3}%"></div>
                  <span class="stats-bar-lbl">${esc(d.label)}</span>
                </div>`;
            }).join("")}
          </div>
        </div>

        <div class="stats-two-col">
          <div class="stats-panel">
            <h3>🏆 Top Bài hát</h3>
            ${(s.topTracks || []).length
              ? (s.topTracks || []).map((t, i) => `
                  <div class="stat-rank-row" data-st-idx="${i}">
                    <span class="stat-rank-num">${i + 1}</span>
                    <img src="${esc(t.thumbnail || ytFallbackThumb(t))}" alt="" onerror="this.style.visibility='hidden'" />
                    <div class="stat-rank-meta">
                      <div class="stat-rank-title">${esc(t.title)}</div>
                      <div class="stat-rank-sub">${esc(t.artist)}</div>
                    </div>
                    <span class="stat-rank-pill">${t.plays} lượt • ${Math.max(1, Math.round((t.seconds || 0) / 60))}p</span>
                  </div>`).join("")
              : `<div class="setting-desc" style="padding:18px 0">Nghe một bài hát trên 10 giây để bắt đầu ghi nhận Top bài hát của bạn.</div>`
            }
          </div>

          <div class="stats-panel">
            <h3>🎤 Top Nghệ sĩ</h3>
            ${(s.topArtists || []).length
              ? (s.topArtists || []).map((a, i) => `
                  <div class="stat-rank-row">
                    <span class="stat-rank-num">${i + 1}</span>
                    <img class="round" src="${esc(a.thumbnail || "")}" alt="" onerror="this.style.visibility='hidden'" />
                    <div class="stat-rank-meta">
                      <div class="stat-rank-title">${esc(a.name)}</div>
                      <div class="stat-rank-sub">${a.plays} lượt nghe</div>
                    </div>
                    <span class="stat-rank-pill">${Math.max(1, Math.round((a.seconds || 0) / 60))} phút</span>
                  </div>`).join("")
              : `<div class="setting-desc" style="padding:18px 0">Chưa có dữ liệu nghệ sĩ trong giai đoạn này.</div>`
            }
          </div>
        </div>
      `;

      $$(".seg-btn[data-speriod]").forEach((b) => {
        b.addEventListener("click", () => {
          appState.statsPeriod = b.dataset.speriod;
          renderStatsView();
        });
      });
      $("#btn-stats-clear")?.addEventListener("click", async () => {
        await api("/api/stats/clear", { method: "POST" }).catch(() => {});
        toast("Đã xóa nhật ký thống kê");
        renderStatsView();
      });
      stage.querySelectorAll(".stat-rank-row[data-st-idx]").forEach((row) => {
        const tr = s.topTracks[Number(row.dataset.stIdx)];
        row.addEventListener("click", () => playTracksList(s.topTracks, Number(row.dataset.stIdx)));
        row.addEventListener("contextmenu", (e) => openTrackContextMenu(e, tr, {}));
      });
    } catch {
      stage.innerHTML = `<div class="empty-state">Không tải được thống kê nghe nhạc.</div>`;
    }
  }
  window.__renderStatsView = renderStatsView;

  /* ========================================================================
     12. DISCORD RICH PRESENCE & LIFECYCLE HOOKS
     ======================================================================== */
  let lastDiscordPush = 0;
  function syncDiscordPresence(force = false) {
    if (appState.desktop?.discordRpc === false) return;
    const now = Date.now();
    if (!force && now - lastDiscordPush < 4000) return;
    lastDiscordPush = now;
    const tr = appState.queue[appState.currentIndex];
    const isPlaying = !player.active.paused && !player.active.ended;
    const dur = isFinite(player.active.duration) && player.active.duration > 0 ? player.active.duration : (tr?.duration || 0);
    fetch("/api/discord/presence", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(
        tr
          ? {
              title: tr.title || "",
              artist: tr.artist || "",
              album: tr.album || "",
              thumbnail: tr.thumbnail || ytFallbackThumb(tr),
              trackId: tr.id || "",
              duration: dur,
              position: player.active.currentTime || 0,
              playing: isPlaying,
            }
          : { title: "" }
      ),
    }).catch(() => {});
  }
  window.__syncDiscordPresence = () => syncDiscordPresence(true);

  window.__onTrackStartedHook = (track) => {
    if (player.isPlayingIntent || (appState.recentTracks || []).length === 0) {
      recordRecentTrack(track);
    }
    listenTracker.track = track;
    listenTracker.accumSec = 0;
    listenTracker.lastTickMs = Date.now();
    syncMiniPlayerInfo();
    syncFocusLyricsView();
    syncDiscordPresence(true);
    if (window.pywebview?.api?.update_tray_track) {
      window.pywebview.api.update_tray_track(track.title || "", track.artist || "", !player.active.paused);
    }
    fetch("/api/cache/register-meta", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ tracks: [track] }),
    }).catch(() => {});
  };

  window.__onTransportStateChanged = (isPlaying) => {
    syncFocusTransportUI(isPlaying);
    syncDiscordPresence(true);
    if (isPlaying) {
      listenTracker.lastTickMs = Date.now();
      startVisualizerLoop();
    } else {
      listenTracker.lastTickMs = 0;
    }
    const tr = appState.queue[appState.currentIndex];
    if (tr && window.pywebview?.api?.update_tray_track) {
      window.pywebview.api.update_tray_track(tr.title || "", tr.artist || "", isPlaying);
    }
  };

  window.__onPlaybackTickHook = (cur, total, lyricIdx) => {
    // Accumulate real listening time for Mini Wrapped
    if (!player.active.paused && !player.active.ended) {
      const now = Date.now();
      if (listenTracker.lastTickMs > 0) {
        const dt = Math.min(2.0, Math.max(0, (now - listenTracker.lastTickMs) / 1000));
        listenTracker.accumSec += dt;
      }
      listenTracker.lastTickMs = now;
    }

    const pct = total > 0 ? Math.max(0, Math.min(100, (cur / total) * 100)) : 0;
    // Update Focus Lyrics scrubber
    if (appState.focusLyricsOpen) {
      const fc = $("#focus-time-cur"), ft = $("#focus-time-tot"), ff = $("#focus-progress-fill");
      if (fc) fc.textContent = fmtTime(cur);
      if (ft) ft.textContent = fmtTime(total);
      if (ff) ff.style.width = `${pct}%`;
    }
    // Update Mini-Player progress & live synced lyric
    if (appState.miniPlayerOpen) {
      const mf = $("#mini-shell-fill"), mt = $("#mini-shell-time");
      if (mf) mf.style.width = `${pct}%`;
      if (mt) mt.textContent = `${fmtTime(cur)} / ${fmtTime(total)}`;
      syncMiniPlayerLyric(lyricIdx);
    }
  };

  window.__closeAllPopups = () => {
    hideContextMenu();
    closeDspModal();
    closeAppModal();
    const sp = $("#sleep-popover");
    if (sp) sp.style.display = "none";
    const lm = $("#np-lyrics-menu-pop");
    if (lm) lm.style.display = "none";
    $$(".bilingual-pop").forEach((p) => { p.style.display = "none"; });
  };

  /* ========================================================================
     13. BIND PRO CONTROLS ONCE DOM IS READY
     ======================================================================== */
  function bindProControls() {
    $("#btn-dsp")?.addEventListener("click", () => openDspModal());
    $("#dsp-modal-backdrop")?.addEventListener("click", (e) => {
      if (e.target.id === "dsp-modal-backdrop") closeDspModal();
    });
    $("#app-modal-backdrop")?.addEventListener("click", (e) => {
      if (e.target.id === "app-modal-backdrop") closeAppModal();
    });

    $("#btn-sleep")?.addEventListener("click", (e) => {
      e.stopPropagation();
      const pop = $("#sleep-popover");
      if (!pop) return;
      const open = pop.style.display !== "none";
      window.__closeAllPopups();
      if (!open) {
        renderSleepPopover();
        pop.style.display = "flex";
      }
    });

    $("#btn-clear-queue")?.addEventListener("click", () => {
      if (appState.queue.length <= 1) {
        appState.queue = [];
        appState.currentIndex = 0;
        player.active.pause();
        player.standby.pause();
        player.isPlayingIntent = false;
        updateTransportUI();
        toast("Đã xóa sạch hàng đợi");
      } else {
        const cur = appState.queue[appState.currentIndex];
        appState.queue = cur ? [cur] : [];
        appState.currentIndex = 0;
        toast("Đã xóa sạch các bài kế tiếp trong hàng đợi");
      }
      player.standbyTrackId = null;
      scheduleSaveState();
      renderQueueIfOpen();
      updateNowPlayingNextChip();
    });

    // Focus Lyrics overlay controls
    $("#focus-btn-close")?.addEventListener("click", () => toggleFocusLyrics(false));
    $("#focus-btn-prev")?.addEventListener("click", () => player.prev());
    $("#focus-btn-play")?.addEventListener("click", () => player.togglePlay());
    $("#focus-btn-next")?.addEventListener("click", () => player.next(true));
    $("#focus-btn-bilingual")?.addEventListener("click", (e) => {
      e.stopPropagation();
      toggleBilingualMenu("#focus-bilingual-pop");
    });
    $("#focus-progress-track")?.addEventListener("click", (e) => {
      const rect = e.currentTarget.getBoundingClientRect();
      const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
      const dur = player.active.duration;
      if (isFinite(dur) && dur > 0) player.seekTo(ratio * dur);
    });

    // Mini-Player controls
    $("#btn-mini-toggle")?.addEventListener("click", () => toggleMiniPlayer());
    $("#mini-btn-expand")?.addEventListener("click", () => toggleMiniPlayer(false));
    $("#mini-shell-art-wrap")?.addEventListener("click", () => toggleMiniPlayer(false));
    $("#mini-btn-tray")?.addEventListener("click", () => {
      if (window.pywebview?.api?.hide_to_tray) window.pywebview.api.hide_to_tray();
      else toast("Tính năng khay hệ thống hoạt động trên app Desktop");
    });
    $("#mini-btn-prev")?.addEventListener("click", () => player.prev());
    $("#mini-btn-play")?.addEventListener("click", () => player.togglePlay());
    $("#mini-btn-next")?.addEventListener("click", () => player.next(true));
    $("#mini-shell-progress")?.addEventListener("click", (e) => {
      const rect = e.currentTarget.getBoundingClientRect();
      const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
      const dur = player.active.duration;
      if (isFinite(dur) && dur > 0) player.seekTo(ratio * dur);
    });

    // Offline pill click & browser online/offline awareness
    $("#offline-pill")?.addEventListener("click", () => {
      appState.downloadsTab = "offline";
      navigate("downloads");
    });
    window.addEventListener("offline", () => {
      setOfflineMode(true, false);
      toast("Mất kết nối mạng — đã tự chuyển sang Chế độ Offline (phát nhạc đã cache)");
    });
    window.addEventListener("online", () => {
      if (appState.desktop.offlineMode) {
        toast("Đã có kết nối mạng trở lại");
      }
    });

    // Close popovers / context menu on outside click
    document.addEventListener("click", (e) => {
      if (!e.target.closest("#ctx-menu")) hideContextMenu();
      if (!e.target.closest(".sleep-wrap")) {
        const sp = $("#sleep-popover");
        if (sp) sp.style.display = "none";
      }
      if (!e.target.closest(".bilingual-wrap")) {
        $$(".bilingual-pop").forEach((p) => { p.style.display = "none"; });
      }
      if (!e.target.closest(".lyrics-menu-wrap")) {
        const lm = $("#np-lyrics-menu-pop");
        if (lm) lm.style.display = "none";
      }
    });
    window.addEventListener("beforeunload", () => flushListeningStats(false));

    updateDspIndicator();
  }

  bindProControls();
})();
