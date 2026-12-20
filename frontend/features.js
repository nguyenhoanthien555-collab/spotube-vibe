/* Sora — Pro Features Controller
 * Audio Studio (10-Band EQ, Crossfade, Auto-Normalize, Speed/Reverb, Visualizer),
 * Bilingual Lyrics, Sleep Timer, Context Menu, Playlists CRUD,
 * Recently Played, Smart Offline & Batch Downloads, Mini Wrapped Stats,
 * Frameless Mini-Player Always-on-Top, System Tray actions & Discord Rich Presence.
 */

(function () {
  /* ========================================================================
     1. AUDIO PRO STUDIO MODAL (10-Band EQ, Crossfade, Normalize, Speed/Reverb)
     ======================================================================== */
  function updateDspIndicator() {
    const btn = $("#btn-np-dsp") || $("#btn-dsp");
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
            ${isSlowed ? "Đang bật: Slowed + Reverb (Bấm để tắt)" : "Bật nhanh: Slowed + Reverb (0.85x)"}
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
        toast("Đã bật Slowed + Reverb (0.85x)");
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
  let cachedVizAccent = "";
  let cachedVizAccentAt = 0;

  function getVizAccentColor() {
    const now = performance.now();
    if (!cachedVizAccent || now - cachedVizAccentAt > 1500) {
      cachedVizAccent = getComputedStyle(document.documentElement).getPropertyValue("--accent-ready").trim() || "#22c55e";
      cachedVizAccentAt = now;
    }
    return cachedVizAccent;
  }

  function drawVizCanvas(canvas, bars, alphaScale = 0.85) {
    if (!canvas || !bars) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const w = canvas.width;
    const h = canvas.height;
    ctx.clearRect(0, 0, w, h);

    const accent = getVizAccentColor();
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

  function applyBassVar(valStr) {
    const amb = $(".ambient-bg");
    if (amb) amb.style.setProperty("--viz-bass", valStr);
    const box = $("#np-cover-box");
    if (box) box.style.setProperty("--viz-bass", valStr);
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
          applyBassVar("0");
          const npC = $("#np-viz-canvas");
          if (npC) npC.getContext("2d")?.clearRect(0, 0, npC.width, npC.height);
          vizRaf = null;
          return;
        }
      } else {
        const rawBass = player.dsp.getBassEnergy();
        smoothBass = smoothBass * 0.65 + rawBass * 0.35;
        if (mode === "glow" || mode === "both") {
          applyBassVar(smoothBass.toFixed(3));
        } else {
          applyBassVar("0");
        }
        if (mode === "bars" || mode === "both") {
          if (appState.view === "nowplaying" && !appState.miniPlayerOpen) {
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
    toast("Hẹn giờ tắt nhạc: Đã dừng sau khi hết bài");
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
    toast(`Đã hẹn giờ tắt nhạc sau ${m} phút`);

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
        toast("Hẹn giờ tắt nhạc đã êm ái dừng phát");
        return;
      }
      updateSleepBadge();
    }, 500);
  }

  function startSleepEndOfTrack() {
    cancelSleepTimer(false);
    sleepState.mode = "end_of_track";
    updateSleepBadge();
    toast("Nhạc sẽ tự dừng sau khi hết bài hiện tại");
  }
  window.__startSleepMinutes = startSleepMinutes;

  function renderSleepPopover() {
    const pop = $("#sleep-popover");
    if (!pop) return;
    pop.innerHTML = `
      <div class="sleep-pop-title">
        <span>Hẹn giờ tắt nhạc</span>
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
    } catch {
      appState.lyricsSubLoading = false;
      if (appState.view === "nowplaying") renderLyricsPanel();
    }
  }
  window.__loadBilingualLyrics = loadBilingualLyrics;

  /* ========================================================================
     5. COMPACT FRAMELESS ALWAYS-ON-TOP MINI-PLAYER & SYSTEM TRAY
     ======================================================================== */
  function syncMiniTransportUI(isPlaying) {
    const mp = $("#mini-icon-play"), mpa = $("#mini-icon-pause");
    if (mp && mpa) {
      mp.style.display = isPlaying ? "none" : "block";
      mpa.style.display = isPlaying ? "block" : "none";
    }
  }

  async function toggleMiniPlayer(force) {
    const next = typeof force === "boolean" ? force : !appState.miniPlayerOpen;
    appState.miniPlayerOpen = next;
    document.body.classList.toggle("mini-player-mode", next);
    $("#btn-mini-toggle")?.classList.toggle("active", next);
    if (next) {
      syncMiniPlayerInfo();
      syncMiniTransportUI(!player.active.paused && !player.active.ended);
      const cur = player.active.currentTime || 0;
      const tr = appState.queue[appState.currentIndex];
      const dur = isFinite(player.active.duration) && player.active.duration > 0 ? player.active.duration : (tr?.duration || 0);
      const pct = dur > 0 ? Math.max(0, Math.min(100, (cur / dur) * 100)) : 0;
      const mf = $("#mini-shell-fill"), mt = $("#mini-shell-time");
      if (mf) mf.style.width = `${pct}%`;
      if (mt) mt.textContent = `${fmtTime(cur)} / ${fmtTime(dur)}`;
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
      $("#mini-shell-artist").textContent = "Sora";
      $("#mini-shell-lyric").textContent = "Chọn bài hát để bắt đầu";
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
  window.__syncMiniPlayerInfo = syncMiniPlayerInfo;

  function syncMiniPlayerLyric(idx) {
    const el = $("#mini-shell-lyric");
    if (!el) return;
    const lines = appState.lyricsData?.synced || [];
    if (lines.length && idx >= 0 && lines[idx] && lines[idx].text) {
      el.textContent = lines[idx].text;
    } else if (lines.length && lines[0] && lines[0].text) {
      el.textContent = lines[0].text;
    } else {
      const tr = appState.queue[appState.currentIndex];
      el.textContent = tr ? (tr.artist || "Sora") : "Sora";
    }
  }

  window.__soraTrayAction = (action) => {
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
      { id: "play_now", label: "Phát ngay" },
      { id: "play_next", label: "Phát kế tiếp" },
      { id: "add_end", label: "Thêm vào cuối hàng đợi" },
      ...(!isLocal ? [{ id: "radio", label: "Tạo Radio từ bài này" }] : []),
      { sep: true },
      { id: "add_pl", label: "Thêm vào Playlist..." },
      ...(!isLocal ? [{ id: "like", label: liked ? "Bỏ thích bài hát" : "Thích bài hát" }] : []),
      ...(!isLocal ? [{ id: "download", label: "Tải xuống (kèm Tag & Bìa)" }] : []),
      ...(!isLocal ? [
        { sep: true },
        { id: "copy_yt", label: "Copy link YouTube" },
        { id: "open_yt", label: "Mở trên YouTube Music" },
      ] : []),
      ...(ctx.playlistId ? [{ sep: true }, { id: "rm_pl", label: "Xóa khỏi Playlist này", danger: true }] : []),
      ...(typeof ctx.queueIndex === "number" && ctx.queueIndex !== appState.currentIndex
        ? [{ sep: true }, { id: "rm_q", label: "Xóa khỏi hàng đợi", danger: true }]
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
          setTrackLiked(track, nextLiked);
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
        <button class="icon-btn subtle" id="appm-close" title="Đóng"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg></button>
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
        <button class="icon-btn subtle" id="appm-close" title="Đóng"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg></button>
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
        <button class="icon-btn subtle" id="appm-close" title="Đóng"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg></button>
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
          ${tracks.length ? `<button class="primary-btn" id="btn-recent-play-all">Phát tất cả</button><button class="secondary-btn" id="btn-recent-clear">Xóa lịch sử</button>` : ""}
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
        toast(`Bắt đầu tải ${remote.length} bài ("${name}") kèm tag & bìa album!`, 3600);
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
                ${tracks.length ? `<button class="primary-btn" id="btn-play-all-offline">Phát tất cả Offline</button>` : ""}
              </div>
            </div>
            ${tracks.length ? `<div style="margin-top:10px;display:flex;gap:8px;align-items:center">
              <input id="offline-search-input" class="modal-input" style="flex:1;height:36px" placeholder="Lọc nhanh bài hát hoặc nghệ sĩ trong cache offline..." />
              <span id="offline-match-count" class="muted-mono" style="font-size:12px;white-space:nowrap">${tracks.length} bài</span>
            </div>` : ""}
          </div>
          <div id="offline-tracks-table"></div>
        `;
        $("#dl-offline-toggle")?.addEventListener("change", (e) => setOfflineMode(e.target.checked));
        $("#btn-play-all-offline")?.addEventListener("click", () => {
          tracks.forEach((t) => { appState.prefetchStatuses[t.id] = "ready"; });
          playTracksList(tracks, 0);
        });
        const tableHost = $("#offline-tracks-table");
        if (tracks.length) {
          renderTrackTable(tableHost, tracks);
          const filterInp = $("#offline-search-input");
          const countLbl = $("#offline-match-count");
          filterInp?.addEventListener("input", () => {
            const q = (filterInp.value || "").trim().toLowerCase();
            const filtered = q
              ? tracks.filter((t) => `${t.title || ""} ${t.artist || ""} ${t.album || ""}`.toLowerCase().includes(q))
              : tracks;
            if (countLbl) countLbl.textContent = `${filtered.length}/${tracks.length} bài`;
            if (filtered.length) renderTrackTable(tableHost, filtered);
            else tableHost.innerHTML = `<div class="empty-state">Không tìm thấy bài phù hợp với "${esc(q)}".</div>`;
          });
        } else {
          tableHost.innerHTML = `<div class="empty-state">Chưa có bài hát nào trong bộ nhớ cache offline.</div>`;
        }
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
      else body.innerHTML = `<div class="empty-state">Chưa tải bài hát nào. Bấm nút Tải về hoặc "Tải cả danh sách" trong bất kỳ Playlist nào!</div>`;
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
        : `Hoàn tất ${j.done - j.failed}/${j.total} bài${j.failed ? ` (${j.failed} lỗi)` : ""}`;
      return `
        <div class="dl-job-card">
          <div class="dl-job-head">
            <div><strong>${esc(j.name)}</strong> <span class="muted-mono" style="margin-left:8px">${pct}%</span></div>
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
            <h3>Top Bài hát</h3>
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
            <h3>Top Nghệ sĩ</h3>
            ${(s.topArtists || []).length
              ? (s.topArtists || []).map((a, i) => {
                  const init = esc((a.name || "A").slice(0, 1).toUpperCase());
                  return `
                  <div class="stat-rank-row">
                    <span class="stat-rank-num">${i + 1}</span>
                    ${a.thumbnail
                      ? `<img class="round" data-av-init="${init}" src="${esc(a.thumbnail)}" alt="" />`
                      : `<span class="stat-rank-av-fallback">${init}</span>`}
                    <div class="stat-rank-meta">
                      <div class="stat-rank-title">${esc(a.name)}</div>
                      <div class="stat-rank-sub">${a.plays} lượt nghe</div>
                    </div>
                    <span class="stat-rank-pill">${Math.max(1, Math.round((a.seconds || 0) / 60))} phút</span>
                  </div>`;
                }).join("")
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
      stage.querySelectorAll("img[data-av-init]").forEach((img) => {
        img.addEventListener("error", () => {
          const sp = document.createElement("span");
          sp.className = "stat-rank-av-fallback";
          sp.textContent = img.dataset.avInit || "A";
          img.replaceWith(sp);
        }, { once: true });
      });
      stage.querySelectorAll(".stat-rank-row[data-st-idx]").forEach((row) => {
        const tr = s.topTracks[Number(row.dataset.stIdx)];
        row.addEventListener("click", () => playTracksList(s.topTracks, Number(row.dataset.stIdx)));
        row.addEventListener("contextmenu", (e) => openTrackContextMenu(e, tr, {}));
      });
    } catch {
      if (appState.view === "stats") {
        stage.innerHTML = `<div class="empty-state">Không tải được thống kê nghe nhạc.</div>`;
      }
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
    syncMiniTransportUI(isPlaying);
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
    // Update Mini-Player progress & live synced lyric
    if (appState.miniPlayerOpen) {
      const mf = $("#mini-shell-fill"), mt = $("#mini-shell-time");
      if (mf) mf.style.width = `${pct}%`;
      if (mt) mt.textContent = `${fmtTime(cur)} / ${fmtTime(total)}`;
      syncMiniPlayerLyric(lyricIdx);
    }
    window.__jamOnPlaybackTick?.(cur, total);
  };

  /* ========================================================================
     14. SORA MOOD FLOW (Home Strip + Taste Onboarding Modal)
     ======================================================================== */
  const safeHex = (c, fb = "#94A3B8") => /^#[0-9A-Fa-f]{6}$/.test(String(c || "").trim()) ? String(c).trim().toUpperCase() : fb;
  const MOOD_ICONS = {
    night_drive: `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>`,
    deep_focus: `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/></svg>`,
    rainy_chill: `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M16 13v8"/><path d="M8 13v8"/><path d="M12 15v8"/><path d="M20 16.58A5 5 0 0 0 18 7h-1.26A8 8 0 1 0 4 15.25"/></svg>`,
    energy_boost: `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/></svg>`,
    deep_sleep: `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/><path d="M19 3v4"/><path d="M21 5h-4"/></svg>`,
    daily_mix: `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l1.9 5.8L20 11l-6.1 2.2L12 19l-1.9-5.8L4 11l6.1-2.2z"/></svg>`,
  };

  let moodCache = null;
  let moodLoadingId = "";

  async function ensureMoodPresets() {
    if (moodCache) return moodCache;
    try {
      const data = await api("/api/mood/presets");
      moodCache = data;
      if (data.taste) {
        appState.tasteGenres = Array.isArray(data.taste.tasteGenres) ? data.taste.tasteGenres : [];
        appState.tasteExplore = Number.isFinite(Number(data.taste.tasteExplore)) ? Number(data.taste.tasteExplore) : 35;
      }
      return data;
    } catch {
      return null;
    }
  }

  function exploreLabel(val) {
    if (val <= 20) return "Ưu tiên bài quen thuộc";
    if (val <= 50) return "Cân bằng quen & mới";
    if (val <= 75) return "Khám phá mở rộng";
    return "Đam mê khám phá nhạc mới";
  }

  async function renderHomeMoodStrip() {
    const host = $("#home-mood-strip");
    if (!host) return;
    const data = await ensureMoodPresets();
    if (!data || appState.view !== "home" || !$("#home-mood-strip")) return;
    const presets = data.presets || [];
    const genreCount = (appState.tasteGenres || []).length;
    host.innerHTML = `
      <div class="mood-strip-head">
        <div>
          <span class="mood-strip-title">Mood Flow</span>
          <span class="mood-strip-sub">Một chạm mở ngay luồng nhạc đúng tâm trạng</span>
        </div>
        <button class="chip-btn mood-taste-btn" id="btn-open-taste-modal">
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M12 2v3"/><path d="M12 19v3"/><path d="M4.93 4.93l2.12 2.12"/><path d="M16.95 16.95l2.12 2.12"/><path d="M2 12h3"/><path d="M19 12h3"/></svg>
          <span>Gu nhạc của bạn${genreCount ? ` (${genreCount})` : ""}</span>
        </button>
      </div>
      <div class="mood-cards-grid">
        ${presets.map((m) => `
          <button class="mood-card ${moodLoadingId === m.id ? "loading" : ""}" data-mood-id="${esc(m.id)}"
            style="--mood-a:${safeHex(m.accent, "#38BDF8")};--mood-b:${safeHex(m.accent2, "#A855F7")}">
            <div class="mood-card-top">
              <span class="mood-icon-wrap">${MOOD_ICONS[m.id] || MOOD_ICONS.daily_mix}</span>
              ${m.autoSleepMinutes ? `<span class="mood-timer-chip">${Number(m.autoSleepMinutes)}p</span>` : ""}
            </div>
            <div class="mood-card-label"><span class="mood-dot"></span><span>${esc(m.label)}</span></div>
            <div class="mood-card-sub">${esc(m.subtitle)}</div>
          </button>`).join("")}
      </div>
    `;
    host.querySelector("#btn-open-taste-modal")?.addEventListener("click", openTasteModal);
    host.querySelectorAll(".mood-card[data-mood-id]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const moodId = btn.dataset.moodId;
        if (!moodId || moodLoadingId) return;
        moodLoadingId = moodId;
        btn.classList.add("loading");
        try {
          const res = await api("/api/mood/start", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ mood: moodId, targetSize: 22 }),
          });
          const tracks = res.tracks || [];
          if (!tracks.length) {
            toast("Chưa tìm thấy bài hát phù hợp — hãy thử chọn thêm thể loại trong Gu nhạc của bạn");
            return;
          }
          playTracksList(tracks, 0);
          if (res.autoSleepMinutes) {
            startSleepMinutes(Number(res.autoSleepMinutes));
            toast(`Bắt đầu "${res.label}" (${tracks.length} bài) • Tự hẹn giờ tắt ${res.autoSleepMinutes} phút`, 3600);
          } else {
            toast(`Bắt đầu "${res.label}" (${tracks.length} bài)`, 3000);
          }
          navigate("nowplaying");
        } catch {
          toast("Không khởi tạo được Mood Flow lúc này");
        } finally {
          moodLoadingId = "";
          btn.classList.remove("loading");
        }
      });
    });
  }
  window.__renderHomeMoodStrip = renderHomeMoodStrip;

  async function openTasteModal() {
    const data = await ensureMoodPresets();
    const genres = data?.genres || [
      { id: "vpop", label: "V-Pop" }, { id: "ballad", label: "Ballad" },
      { id: "rap_viet", label: "Rap Việt" }, { id: "indie", label: "Indie" },
      { id: "jpop_anime", label: "J-Pop / Anime" }, { id: "us_uk", label: "US-UK" },
      { id: "lofi", label: "Lo-fi" }, { id: "rnb", label: "R&B" },
      { id: "bolero", label: "Bolero" },
    ];
    const backdrop = $("#app-modal-backdrop");
    const card = $("#app-modal");
    if (!backdrop || !card) return;
    const selected = new Set(appState.tasteGenres || []);
    let explore = Number.isFinite(Number(appState.tasteExplore)) ? Number(appState.tasteExplore) : 35;

    const renderBody = () => {
      card.innerHTML = `
        <div class="modal-header">
          <div>
            <h3>Gu nhạc của bạn</h3>
            <div class="setting-desc">Đồng bộ 2 chiều qua Sora Cloud giữa PC và Mobile</div>
          </div>
          <button class="icon-btn subtle" id="appm-close" title="Đóng"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg></button>
        </div>
        <div class="taste-section">
          <div class="taste-label">Thể loại yêu thích</div>
          <div class="taste-genres-grid">
            ${genres.map((g) => `<button class="taste-genre-pill ${selected.has(g.id) ? "active" : ""}" data-gid="${esc(g.id)}">${esc(g.label)}</button>`).join("")}
          </div>
        </div>
        <div class="taste-section">
          <div class="taste-slider-head">
            <span class="taste-label" style="margin:0">Quen thuộc ↔ Khám phá</span>
            <span class="muted-mono" id="taste-explore-val">${explore}%</span>
          </div>
          <input id="taste-explore-range" type="range" class="dsp-range taste-range" min="0" max="100" step="5" value="${explore}" />
          <div class="taste-slider-ends">
            <span>Quen thuộc</span>
            <span id="taste-explore-desc" class="taste-explore-desc">${exploreLabel(explore)}</span>
            <span>Khám phá</span>
          </div>
        </div>
        <div style="display:flex;justify-content:flex-end;gap:8px;margin-top:6px">
          <button class="secondary-btn" id="appm-cancel">Hủy</button>
          <button class="primary-btn" id="taste-save-btn">Lưu &amp; áp dụng</button>
        </div>
      `;
      card.querySelector("#appm-close")?.addEventListener("click", closeAppModal);
      card.querySelector("#appm-cancel")?.addEventListener("click", closeAppModal);
      card.querySelectorAll("[data-gid]").forEach((pill) => {
        pill.addEventListener("click", () => {
          const id = pill.dataset.gid;
          if (selected.has(id)) selected.delete(id);
          else selected.add(id);
          pill.classList.toggle("active", selected.has(id));
        });
      });
      const range = card.querySelector("#taste-explore-range");
      range?.addEventListener("input", () => {
        explore = Number(range.value);
        const vEl = card.querySelector("#taste-explore-val");
        const dEl = card.querySelector("#taste-explore-desc");
        if (vEl) vEl.textContent = `${explore}%`;
        if (dEl) dEl.textContent = exploreLabel(explore);
      });
      card.querySelector("#taste-save-btn")?.addEventListener("click", async () => {
        const list = Array.from(selected);
        try {
          const res = await api("/api/mood/taste", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ tasteGenres: list, tasteExplore: explore }),
          });
          appState.tasteGenres = res.tasteGenres || list;
          appState.tasteExplore = Number(res.tasteExplore ?? explore);
          if (moodCache) moodCache.taste = { tasteGenres: appState.tasteGenres, tasteExplore: appState.tasteExplore };
          closeAppModal();
          renderHomeMoodStrip();
          toast("Đã lưu gu nhạc của bạn!");
        } catch {
          toast("Không lưu được cài đặt gu nhạc");
        }
      });
    };
    renderBody();
    backdrop.style.display = "flex";
  }
  window.__openTasteModal = openTasteModal;

  /* ========================================================================
     15. SORA JAM (Synced Listening Rooms + Discord Roles + Floating Reactions)
     ======================================================================== */
  const DISCORD_COLORS = [
    "#EF4444", "#F97316", "#F59E0B", "#22C55E", "#14B8A6", "#38BDF8",
    "#6366F1", "#A855F7", "#EC4899", "#FB7185", "#EAB308", "#94A3B8",
  ];
  const JAM_REACTIONS = ["🔥", "❤️", "✨", "😭", "🎧"];

  function clampAudioOffsetMs(v) {
    const n = Math.round(Number(v) || 0);
    return Math.max(-500, Math.min(500, n));
  }

  function loadStoredAudioOffsetMs() {
    try {
      return clampAudioOffsetMs(localStorage.getItem("sora_jam_audio_offset_ms") || 0);
    } catch {
      return 0;
    }
  }

  const jamState = {
    inRoom: false,
    room: null,
    members: [],
    me: null,
    status: { displayName: "", guestName: "", isSignedIn: false, rttMs: 0, clockOffsetMs: 0 },
    clockOffsetMs: 0,
    rttMs: 0,
    lastDriftMs: 0,
    lastDriftAction: "none",
    pollTimer: null,
    driftTimer: null,
    polling: false,
    applyingRemote: false,
    suppressBroadcastUntil: 0,
    loadingTrackId: "",
    prefetchedTrackId: "",
    lastDriftSeekAt: 0,
    lastRenderKey: "",
    audioOffsetMs: loadStoredAudioOffsetMs(),
    messages: [],
    voicePeers: [],
    sideTab: "chat",
    unreadChatCount: 0,
    seenChatIds: new Set(),
    chatPrimed: false,
    chatDraft: "",
    chatSending: false,
    seenReactionIds: new Set(),
    reactionsPrimed: false,
    prebufferedTrackId: "",
    searchResults: [],
    searchBusy: false,
    searchQuery: "",
    searchTimer: null,
    lobbyTab: "join",
    showNickEdit: false,
    customNickname: "",
    lastSyncedTrackId: "",
    roleEditorId: null,
    radioBusy: false,
    clearBusy: false,
    lastSyncSig: "",
    lastVoiceSig: "",
    lastChatSig: "",
    syncSummary: null,
    reportedEpoch: "",
    reportedStatus: "",
    goTimer: null,
    scheduledEpoch: "",
    scheduledStartSrvMs: 0,
    prepareGuardTimer: null,
    failedTrackId: "",
    prewarmQueueSig: "",
    lockedTicks: 0,
    fadeTimer: null,
    settingsOpen: false,
  };

  function jamCan(perm) {
    if (!jamState.inRoom || !jamState.me) return false;
    if (jamState.me.isHost) return true;
    return !!(jamState.me.permissions && jamState.me.permissions[perm]);
  }

  function isJamSuppressed() {
    return jamState.applyingRemote || Date.now() < jamState.suppressBroadcastUntil;
  }

  function suppressJamBroadcast(ms = 2800) {
    jamState.suppressBroadcastUntil = Math.max(jamState.suppressBroadcastUntil, Date.now() + Math.max(0, ms));
  }

  function resetJamTransientState() {
    jamState.loadingTrackId = "";
    jamState.prefetchedTrackId = "";
    jamState.lastDriftSeekAt = 0;
    jamState.suppressBroadcastUntil = 0;
    jamState.lastRenderKey = "";
    jamState.lastDriftMs = 0;
    jamState.lastDriftAction = "none";
    jamState.messages = [];
    jamState.voicePeers = [];
    jamState.unreadChatCount = 0;
    jamState.seenChatIds.clear();
    jamState.chatPrimed = false;
    jamState.chatDraft = "";
    jamState.chatSending = false;
    jamState.radioBusy = false;
    jamState.clearBusy = false;
    jamState.lastSyncSig = "";
    jamState.lastVoiceSig = "";
    jamState.lastChatSig = "";
    jamState.syncSummary = null;
    jamState.reportedEpoch = "";
    jamState.reportedStatus = "";
    jamState.scheduledEpoch = "";
    jamState.scheduledStartSrvMs = 0;
    jamState.failedTrackId = "";
    jamState.prewarmQueueSig = "";
    jamState.lockedTicks = 0;
    if (jamState.goTimer) {
      clearTimeout(jamState.goTimer);
      jamState.goTimer = null;
    }
    if (jamState.prepareGuardTimer) {
      clearTimeout(jamState.prepareGuardTimer);
      jamState.prepareGuardTimer = null;
    }
    if (jamState.fadeTimer) {
      clearInterval(jamState.fadeTimer);
      jamState.fadeTimer = null;
    }
  }

  function updateJamIndicators() {
    const dot = $("#nav-jam-dot");
    const pill = $("#jam-player-pill");
    const codeEl = $("#jam-player-pill-code");
    const cntEl = $("#jam-player-pill-count");
    if (dot) dot.style.display = jamState.inRoom ? "inline-block" : "none";
    if (pill) pill.style.display = jamState.inRoom ? "inline-flex" : "none";
    if (jamState.inRoom && jamState.room) {
      if (codeEl) codeEl.textContent = jamState.room.roomCode || "JAM";
      if (cntEl) cntEl.textContent = String((jamState.members || []).length || 1);
    }
    renderNowPlayingJamReactions();
  }

  function spawnFloatingReaction(emoji, roleColor = "#38BDF8", senderName = "") {
    const layer = $("#jam-reaction-layer");
    if (!layer || !JAM_REACTIONS.includes(emoji)) return;
    const el = document.createElement("div");
    el.className = "jam-float-particle";
    const startX = 18 + Math.random() * 64; // viewport %
    const driftX = (Math.random() - 0.5) * 110;
    const rot = (Math.random() - 0.5) * 28;
    const dur = 2100 + Math.random() * 700;
    el.style.left = `${startX}%`;
    el.style.setProperty("--rx-drift", `${driftX.toFixed(1)}px`);
    el.style.setProperty("--rx-rot", `${rot.toFixed(1)}deg`);
    el.style.setProperty("--rx-dur", `${Math.round(dur)}ms`);
    el.style.setProperty("--rx-color", safeHex(roleColor, "#38BDF8"));
    el.innerHTML = `<span class="jam-fp-emoji">${emoji}</span>${senderName ? `<span class="jam-fp-name">${esc(senderName)}</span>` : ""}`;
    layer.appendChild(el);
    // Keep DOM lean during bursts
    while (layer.children.length > 26) layer.firstElementChild?.remove();
    setTimeout(() => el.remove(), dur + 120);
  }

  function renderNowPlayingJamReactions() {
    const bar = $("#np-jam-react-bar");
    if (!bar) return;
    if (!jamState.inRoom) {
      bar.style.display = "none";
      bar.innerHTML = "";
      return;
    }
    bar.style.display = "inline-flex";
    bar.innerHTML = `<span class="np-jam-tag">JAM ${esc(jamState.room?.roomCode || "")}</span>` +
      JAM_REACTIONS.map((em) => `<button class="jam-rx-mini" data-jrx="${em}" title="Gửi biểu cảm ${em}">${em}</button>`).join("");
    bar.querySelectorAll("[data-jrx]").forEach((b) => {
      b.addEventListener("click", () => sendJamReaction(b.dataset.jrx));
    });
  }
  window.__renderNowPlayingJamReactions = renderNowPlayingJamReactions;

  function applyJamSnapshot(data, isInitialJoin = false) {
    if (!data) return;
    if (data.status) jamState.status = data.status;
    if (data.kicked) {
      stopJamPolling();
      window.SoraJamVoice?.leave?.({ skipRemote: data.kickedReason === "superseded" });
      jamState.inRoom = false;
      jamState.room = null;
      jamState.members = [];
      jamState.me = null;
      jamState.reactionsPrimed = false;
      jamState.seenReactionIds.clear();
      resetJamTransientState();
      updateJamIndicators();
      toast(
        data.notice ||
          (data.kickedReason === "superseded"
            ? "Tài khoản này vừa tham gia Sora Jam ở thiết bị khác — thiết bị này đã thoát phòng."
            : "Bạn đã bị mời rời khỏi phòng Sora Jam"),
        4200
      );
      if (appState.view === "jam") renderJamView();
      return;
    }
    if (data.closed || !data.inRoom || !data.room) {
      const wasIn = jamState.inRoom;
      stopJamPolling();
      window.SoraJamVoice?.leave?.();
      jamState.inRoom = false;
      jamState.room = null;
      jamState.members = [];
      jamState.me = null;
      jamState.reactionsPrimed = false;
      jamState.seenReactionIds.clear();
      resetJamTransientState();
      updateJamIndicators();
      if (wasIn && data.closed) toast("Phòng Sora Jam đã đóng");
      if (appState.view === "jam") renderJamView();
      return;
    }

    jamState.inRoom = true;
    jamState.room = data.room;
    jamState.members = Array.isArray(data.members) ? data.members : [];
    jamState.me = data.me || null;
    if (Array.isArray(data.voicePeers)) jamState.voicePeers = data.voicePeers;
    if (Array.isArray(data.messages)) {
      const prevLen = jamState.messages.length;
      jamState.messages = data.messages;
      if (isInitialJoin || !jamState.chatPrimed) {
        jamState.seenChatIds.clear();
        data.messages.forEach((m) => m?.id && jamState.seenChatIds.add(m.id));
        jamState.chatPrimed = true;
        jamState.unreadChatCount = 0;
      } else {
        let freshCount = 0;
        data.messages.forEach((m) => {
          if (m?.id && !jamState.seenChatIds.has(m.id)) {
            jamState.seenChatIds.add(m.id);
            if (m.uid !== jamState.me?.uid) freshCount++;
          }
        });
        if (freshCount > 0 && (appState.view !== "jam" || jamState.sideTab !== "chat")) {
          jamState.unreadChatCount = Math.min(99, jamState.unreadChatCount + freshCount);
        }
      }
      if (data.messages.length !== prevLen) jamState._scrollChatBottom = true;
    }
    if (Number.isFinite(Number(data.clockOffsetMs))) jamState.clockOffsetMs = Number(data.clockOffsetMs);
    if (Number.isFinite(Number(data.rttMs))) jamState.rttMs = Number(data.rttMs);
    if (data.syncSummary && typeof data.syncSummary === "object") {
      jamState.syncSummary = data.syncSummary;
    }

    // Handle floating reactions (skip historical items when first joining)
    const rxs = jamState.room?.state?.reactions || [];
    if (isInitialJoin || !jamState.reactionsPrimed) {
      jamState.seenReactionIds.clear();
      rxs.forEach((r) => jamState.seenReactionIds.add(r.id));
      jamState.reactionsPrimed = true;
    } else {
      rxs.forEach((r) => {
        if (r && r.id && !jamState.seenReactionIds.has(r.id)) {
          jamState.seenReactionIds.add(r.id);
          if (appState.view === "jam" || appState.view === "nowplaying") {
            spawnFloatingReaction(r.emoji, r.roleColor, r.senderName);
          }
        }
      });
    }

    syncJamAudioAndLyrics();
    updateJamIndicators();
    if (appState.view === "jam") {
      const mSig = jamState.members
        .map((m) => `${m.uid}:${m.roleId}:${m.online ? 1 : 0}:${m.displayName || ""}:${(m.avatar || "").length}`)
        .join(",");
      const rSig = Object.entries(pb.readyMap || {}).sort().map(([k, v]) => `${k}=${v}`).join(",");
      const nextKey = `${jamState.room?.roomCode || ""}|${jamState.room?.revision || 0}|${pb.syncPhase || ""}|${rSig}|${jamState.failedTrackId || ""}|${mSig}|${jamState.me?.roleId || ""}`;
      const typingSearch = document.activeElement?.id === "jam-search-input";
      const typingChat = document.activeElement?.id === "jam-chat-input";
      if (!typingSearch && !typingChat && (jamState.lastRenderKey !== nextKey || !$("#jam-sync-badge-el"))) {
        jamState.lastRenderKey = nextKey;
        renderJamView();
      } else {
        updateJamSyncBadgeDom();
        renderJamChatListDom();
        renderJamVoiceDom();
      }
    }
  }

  function computeJamTargetMs(pb, includeLocalOffset = true) {
    if (!pb) return 0;
    const anchorPos = Math.max(0, Number(pb.anchorPositionMs || 0));
    if (!pb.isPlaying) return anchorPos;
    const anchorSrv = Number(pb.anchorServerMs || 0);
    const rate = Math.max(0.5, Math.min(2.0, Number(pb.playbackRate || 1.0)));
    const srvNow = Date.now() + Number(jamState.clockOffsetMs || 0);
    const localOff = includeLocalOffset ? Number(jamState.audioOffsetMs || 0) : 0;
    return Math.max(0, Math.round(anchorPos + (srvNow - anchorSrv) * rate + localOff));
  }

  function computeJamDriftAction(targetMs, actualMs) {
    const d = Math.round(targetMs - actualMs);
    const ad = Math.abs(d);
    if (ad <= 40) return { action: "none", driftMs: d, rate: 1.0, seekMs: null };
    if (ad <= 900) {
      const delta = Math.min(0.06, Math.max(0.015, ad / 1800));
      const rate = Number((d > 0 ? 1.0 + delta : 1.0 - delta).toFixed(3));
      return { action: "nudge", driftMs: d, rate, seekMs: null };
    }
    return { action: "seek", driftMs: d, rate: 1.0, seekMs: Math.max(0, targetMs + 60) };
  }

  function updateJamSyncBadgeDom() {
    const el = $("#jam-sync-badge-el");
    if (!el) return;
    const lat = latencyBadgeInfo();
    const sig = `${lat.cls}|${lat.text}`;
    if (jamState.lastSyncSig === sig && el.classList.contains(lat.cls)) return;
    jamState.lastSyncSig = sig;
    el.className = `jam-sync-badge ${lat.cls}`;
    el.innerHTML = `<span class="jam-sync-dot"></span>${esc(lat.text)}`;
  }

  function setDeckPreservesPitch(deck) {
    if (!deck) return;
    try {
      if ("preservesPitch" in deck) deck.preservesPitch = true;
      if ("mozPreservesPitch" in deck) deck.mozPreservesPitch = true;
      if ("webkitPreservesPitch" in deck) deck.webkitPreservesPitch = true;
    } catch {}
  }

  function runJamDriftLock() {
    if (!jamState.inRoom || !jamState.room) return;
    const pb = jamState.room.state?.playback;
    const track = pb?.track;
    const curTrack = appState.queue[appState.currentIndex];
    const deck = player.active;
    if (!track || !track.id || !curTrack || curTrack.id !== track.id || !deck) {
      updateJamSyncBadgeDom();
      return;
    }
    const syncPhase = String(pb?.syncPhase || (pb?.isPlaying ? "playing" : "paused"));
    const srvNow = Date.now() + Number(jamState.clockOffsetMs || 0);
    const futureLeadMs = pb?.isPlaying && Number(pb?.anchorServerMs || 0) > srvNow + 40
      ? Number(pb.anchorServerMs) - srvNow
      : 0;

    if (syncPhase === "preparing") {
      jamState.lastDriftAction = "preparing";
      updateJamSyncBadgeDom();
      return;
    }
    if (futureLeadMs > 0) {
      jamState.lastDriftAction = "scheduled";
      updateJamSyncBadgeDom();
      return;
    }
    if (player.isLoading || deck.readyState < 2 || !isFinite(deck.duration) || deck.duration <= 0) {
      jamState.lastDriftAction = pb.isPlaying ? "loading" : "none";
      updateJamSyncBadgeDom();
      return;
    }
    jamState.loadingTrackId = "";
    jamState.failedTrackId = "";
    const baseRate = Math.max(0.5, Math.min(2.0, Number(pb.playbackRate || 1.0)));
    const shouldPlay = !!pb.isPlaying;
    setDeckPreservesPitch(deck);

    const targetMs = computeJamTargetMs(pb, true);
    const actualMs = (deck.currentTime || 0) * 1000;
    const corr = computeJamDriftAction(targetMs, actualMs);
    jamState.lastDriftMs = corr.driftMs;
    jamState.lastDriftAction = corr.action;
    if (shouldPlay && Math.abs(corr.driftMs) <= 40) {
      jamState.lockedTicks = Math.min(20, (jamState.lockedTicks || 0) + 1);
    } else {
      jamState.lockedTicks = 0;
    }

    if (shouldPlay) {
      if (corr.action === "seek" && corr.seekMs != null && Date.now() - jamState.lastDriftSeekAt >= 2500) {
        suppressJamBroadcast(1800);
        try {
          deck.currentTime = Math.max(0, Math.min(deck.duration - 0.1, corr.seekMs / 1000));
        } catch {}
        deck.playbackRate = baseRate;
        jamState.lastDriftSeekAt = Date.now();
        updateTransportUI();
      } else if (corr.action === "nudge") {
        const wantRate = Number((baseRate * corr.rate).toFixed(3));
        if (Math.abs(deck.playbackRate - wantRate) >= 0.004) deck.playbackRate = wantRate;
      } else if (corr.action === "none") {
        if (Math.abs(deck.playbackRate - baseRate) >= 0.004) deck.playbackRate = baseRate;
      }
    } else {
      if (Math.abs(deck.playbackRate - baseRate) >= 0.004) deck.playbackRate = baseRate;
      if (Math.abs(corr.driftMs) > 900 && Date.now() - jamState.lastDriftSeekAt >= 2500) {
        suppressJamBroadcast(1800);
        try {
          deck.currentTime = Math.max(0, Math.min(deck.duration - 0.1, targetMs / 1000));
        } catch {}
        jamState.lastDriftSeekAt = Date.now();
        updateTransportUI();
      }
    }
    updateJamSyncBadgeDom();
  }

  function startJamDriftLoop() {
    stopJamDriftLoop();
    jamState.driftTimer = setInterval(runJamDriftLock, 250);
  }

  function stopJamDriftLoop() {
    if (jamState.driftTimer) {
      clearInterval(jamState.driftTimer);
      jamState.driftTimer = null;
    }
  }

  function clearJamGoTimer() {
    if (jamState.goTimer) {
      clearTimeout(jamState.goTimer);
      jamState.goTimer = null;
    }
  }

  function clearJamPrepareGuard() {
    if (jamState.prepareGuardTimer) {
      clearTimeout(jamState.prepareGuardTimer);
      jamState.prepareGuardTimer = null;
    }
  }

  function fadeDeckIn(deck, targetVol) {
    if (!deck) return;
    if (jamState.fadeTimer) {
      clearInterval(jamState.fadeTimer);
      jamState.fadeTimer = null;
    }
    const dspManaged = !!(player.dsp?.ready && player.dsp?.masterGain);
    const endVol = dspManaged
      ? 1
      : Math.max(0, Math.min(1, Number(targetVol ?? appState.volume ?? 0.85)));
    if (appState.muted || endVol <= 0.01) {
      player.applyVolume();
      return;
    }
    try {
      deck.volume = 0;
    } catch {}
    let step = 0;
    const totalSteps = 8;
    jamState.fadeTimer = setInterval(() => {
      step++;
      const frac = Math.min(1, step / totalSteps);
      try {
        deck.volume = Math.max(0, Math.min(1, endVol * frac));
      } catch {}
      if (step >= totalSteps) {
        clearInterval(jamState.fadeTimer);
        jamState.fadeTimer = null;
        player.applyVolume();
      }
    }, 30);
  }

  function reportJamReady(epoch, status = "r") {
    if (!jamState.inRoom || !epoch) return;
    if (jamState.reportedEpoch === epoch && jamState.reportedStatus === status) return;
    jamState.reportedEpoch = epoch;
    jamState.reportedStatus = status;
    api("/api/jam/sync/ready", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ epoch, status }),
    })
      .then((snap) => {
        if (snap && jamState.inRoom) applyJamSnapshot(snap);
      })
      .catch(() => {
        if (jamState.reportedEpoch === epoch && jamState.reportedStatus === status) {
          jamState.reportedStatus = "";
        }
      });
  }

  window.__jamOnTrackLoadFailed = (track) => {
    if (!jamState.inRoom || !jamState.room) return false;
    const pb = jamState.room.state?.playback || {};
    const curJamTrack = pb.track;
    if (!curJamTrack || !track || curJamTrack.id !== track.id) return false;
    clearJamPrepareGuard();
    jamState.loadingTrackId = "";
    jamState.failedTrackId = track.id;
    jamState.lastDriftAction = "failed";
    if (pb.syncPhase === "preparing" && pb.trackEpoch) {
      reportJamReady(pb.trackEpoch, "f");
    }
    updateJamSyncBadgeDom();
    if (appState.view === "jam") renderJamView();
    return true;
  };

  function prewarmJamTopQueue(upcomingTracks) {
    const top = (upcomingTracks || []).slice(0, 3).filter((t) => t && t.id && t.source !== "local");
    if (!top.length) return;
    const sig = top.map((t) => t.id).join(",");
    if (jamState.prewarmQueueSig === sig) return;
    jamState.prewarmQueueSig = sig;
    fetch("/api/prefetch", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ ids: top.map((t) => t.id) }),
    })
      .then((r) => r.json())
      .then((data) => {
        Object.assign(appState.prefetchStatuses, data.statuses || {});
        if (top[0]) player.preloadStandbyIfReady(top[0]);
      })
      .catch(() => {});
    fetch("/api/lyrics/prefetch", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        tracks: top.slice(0, 2).map((t) => ({
          id: t.id || "",
          title: t.title || "",
          artist: t.artist || "",
          duration: Number(t.duration || 0),
        })),
      }),
    }).catch(() => {});
  }

  function syncJamAudioAndLyrics() {
    if (!jamState.inRoom || !jamState.room) return;
    const st = jamState.room.state || {};
    const pb = st.playback || {};
    const jamOffsetSec = Math.max(-2, Math.min(2, Number(pb.lyricOffsetMs || 0) / 1000));
    if (appState.lyricsData && Math.abs((appState.lyricsData.offset || 0) - jamOffsetSec) >= 0.05) {
      appState.lyricsData.offset = jamOffsetSec;
    }

    // Continuously pre-warm top 3 tracks in shared queue so track switches are near-instant!
    const upcomingTracks = (st.queue || []).map((q) => q.track).filter(Boolean);
    prewarmJamTopQueue(upcomingTracks);

    const track = pb.track;
    if (!track || !track.id) return;

    // Immediately pre-warm audio head-chunk and synced lyrics once per track
    if (jamState.prefetchedTrackId !== track.id) {
      jamState.prefetchedTrackId = track.id;
      fetch("/api/prefetch", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids: [track.id] }),
      }).catch(() => {});
      if (appState.lyricsTrackId !== track.id && typeof fetchLyricsFor === "function") {
        fetchLyricsFor(track);
      }
    }

    const syncPhase = String(pb.syncPhase || (pb.isPlaying ? "playing" : "paused"));
    const epoch = String(pb.trackEpoch || "");
    const srvNow = Date.now() + Number(jamState.clockOffsetMs || 0);
    const anchorSrv = Number(pb.anchorServerMs || 0);
    const startDelayMs = pb.isPlaying && anchorSrv > srvNow + 35 ? anchorSrv - srvNow : 0;

    // Keep Sora PC queue aligned with Jam track + upcoming shared queue
    jamState.applyingRemote = true;
    try {
      const deck = player.active;
      const curTrack = appState.queue[appState.currentIndex];
      const shouldPlay = !!pb.isPlaying;
      const trackChanged = !curTrack || curTrack.id !== track.id;
      const deckUnloaded = !deck.src || !!deck.error || deck.readyState === 0;

      // === PHASE 1: TWO-PHASE READY-BARRIER (hold everyone at 00:00 until ready or deadline) ===
      if (syncPhase === "preparing") {
        clearJamGoTimer();
        jamState.scheduledEpoch = "";
        jamState.scheduledStartSrvMs = 0;
        if (trackChanged || deckUnloaded) {
          appState.queue = [track, ...upcomingTracks];
          appState.currentIndex = 0;
          jamState.lastSyncedTrackId = track.id;
          jamState.loadingTrackId = track.id;
          jamState.failedTrackId = "";
          jamState.prebufferedTrackId = "";
          suppressJamBroadcast(4000);
          player.loadAndPlay(0, { autoplay: false });
          const loadToken = player.playToken;
          const targetDeck = player.active;
          const onReady = () => {
            if (!jamState.inRoom || player.playToken !== loadToken || appState.queue[appState.currentIndex]?.id !== track.id) return;
            clearJamPrepareGuard();
            jamState.loadingTrackId = "";
            const seekSec = Math.max(0, Number(pb.anchorPositionMs || 0) / 1000);
            try {
              if (isFinite(targetDeck.duration) && targetDeck.duration > 0) {
                targetDeck.currentTime = Math.min(targetDeck.duration - 0.1, seekSec);
              }
            } catch {}
            reportJamReady(epoch, "r");
          };
          const onErr = () => {
            if (player.playToken !== loadToken) return;
            clearJamPrepareGuard();
            jamState.loadingTrackId = "";
            jamState.failedTrackId = track.id;
            reportJamReady(epoch, "f");
          };
          clearJamPrepareGuard();
          jamState.prepareGuardTimer = setTimeout(() => {
            if (player.playToken === loadToken && targetDeck.readyState < 2 && jamState.inRoom) {
              jamState.failedTrackId = track.id;
              reportJamReady(epoch, "f");
              updateJamSyncBadgeDom();
              if (appState.view === "jam") renderJamView();
            }
          }, 7000);
          if (targetDeck.readyState >= 2) {
            onReady();
          } else {
            targetDeck.addEventListener("canplay", onReady, { once: true });
            targetDeck.addEventListener("error", onErr, { once: true });
          }
        } else if (deck.readyState >= 2) {
          if (!deck.paused) {
            suppressJamBroadcast(1200);
            player.isPlayingIntent = false;
            deck.pause();
          }
          clearJamPrepareGuard();
          jamState.loadingTrackId = "";
          reportJamReady(epoch, "r");
        }
        jamState.lastDriftAction = "preparing";
        updateJamSyncBadgeDom();
        updateTransportUI();
        return;
      }

      // === PHASE 2A: SCHEDULED FUTURE GO (all devices open sound at exact same t = 0!) ===
      if (shouldPlay && startDelayMs > 0) {
        if (trackChanged || deckUnloaded) {
          appState.queue = [track, ...upcomingTracks];
          appState.currentIndex = 0;
          jamState.lastSyncedTrackId = track.id;
          jamState.loadingTrackId = track.id;
          suppressJamBroadcast(3500);
          player.loadAndPlay(0, { autoplay: false });
        }
        if (!deck.paused) {
          suppressJamBroadcast(1200);
          player.isPlayingIntent = false;
          deck.pause();
        }
        const needSchedule = jamState.scheduledEpoch !== epoch || Math.abs(jamState.scheduledStartSrvMs - anchorSrv) > 80;
        if (needSchedule) {
          clearJamGoTimer();
          jamState.scheduledEpoch = epoch;
          jamState.scheduledStartSrvMs = anchorSrv;
          const fireMs = Math.max(0, anchorSrv - (Date.now() + Number(jamState.clockOffsetMs || 0)));
          const fireToken = player.playToken;
          jamState.goTimer = setTimeout(() => {
            jamState.goTimer = null;
            if (!jamState.inRoom || player.playToken !== fireToken) return;
            const livePb = jamState.room?.state?.playback || pb;
            if (!livePb.isPlaying) return;
            const d = player.active;
            const startSec = Math.max(0, Number(livePb.anchorPositionMs || 0) / 1000);
            suppressJamBroadcast(2000);
            try {
              if (isFinite(d.duration) && d.duration > 0) {
                d.currentTime = Math.min(d.duration - 0.1, startSec);
              }
            } catch {}
            player.isPlayingIntent = true;
            player.applyVolume();
            d.play().catch(() => {});
            jamState.lastDriftMs = 0;
            jamState.lastDriftAction = "none";
            jamState.lastDriftSeekAt = Date.now();
            updateJamSyncBadgeDom();
            updateTransportUI();
          }, fireMs);
        }
        jamState.lastDriftAction = "scheduled";
        updateJamSyncBadgeDom();
        updateTransportUI();
        return;
      }

      if (player.isLoading && jamState.loadingTrackId === track.id && !trackChanged) {
        if (!shouldPlay && !deck.paused) {
          suppressJamBroadcast(2000);
          player.isPlayingIntent = false;
          deck.pause();
        }
        jamState.lastDriftAction = shouldPlay ? "loading" : "none";
        updateJamSyncBadgeDom();
        updateTransportUI();
        return;
      }

      if (trackChanged || (shouldPlay && deckUnloaded)) {
        clearJamGoTimer();
        appState.queue = [track, ...upcomingTracks];
        appState.currentIndex = 0;
        jamState.lastSyncedTrackId = track.id;
        jamState.loadingTrackId = track.id;
        jamState.failedTrackId = "";
        jamState.prebufferedTrackId = "";
        suppressJamBroadcast(3500);
        // Late-joiner / catch-up: load paused, seek to predicted target, then fade-in cleanly!
        player.loadAndPlay(0, { autoplay: false });
        const loadToken = player.playToken;
        const targetDeck = player.active;
        const doJoinSeek = () => {
          if (!jamState.inRoom || player.playToken !== loadToken || appState.queue[appState.currentIndex]?.id !== track.id) return;
          jamState.loadingTrackId = "";
          const livePb = jamState.room?.state?.playback || pb;
          const liveTarget = computeJamTargetMs(livePb, true);
          if (liveTarget > 400 && isFinite(targetDeck.duration) && targetDeck.duration > 0) {
            suppressJamBroadcast(2500);
            try {
              targetDeck.currentTime = Math.max(
                0,
                Math.min(targetDeck.duration - 0.1, (liveTarget + (livePb.isPlaying ? 80 : 0)) / 1000)
              );
              jamState.lastDriftSeekAt = Date.now();
              jamState.lastDriftMs = 0;
              jamState.lastDriftAction = "none";
            } catch {}
          }
          if (livePb.isPlaying) {
            player.isPlayingIntent = true;
            try {
              targetDeck.volume = 0;
            } catch {}
            targetDeck.play().then(() => fadeDeckIn(targetDeck, appState.volume)).catch(() => {
              player.applyVolume();
            });
          } else {
            player.applyVolume();
          }
          runJamDriftLock();
        };
        const clearLoading = () => {
          if (player.playToken === loadToken && jamState.loadingTrackId === track.id) {
            jamState.loadingTrackId = "";
          }
        };
        if (targetDeck.readyState >= 2) doJoinSeek();
        else {
          targetDeck.addEventListener("canplay", doJoinSeek, { once: true });
          targetDeck.addEventListener("error", clearLoading, { once: true });
        }
        return;
      }

      if (player.isLoading || deck.readyState < 2) {
        if (!shouldPlay && !deck.paused) {
          suppressJamBroadcast(2000);
          player.isPlayingIntent = false;
          deck.pause();
        }
        jamState.lastDriftAction = shouldPlay ? "loading" : "none";
        updateJamSyncBadgeDom();
        updateTransportUI();
        return;
      }

      // Sync play / pause intent
      jamState.loadingTrackId = "";
      if (shouldPlay && deck.paused) {
        suppressJamBroadcast(2000);
        player.isPlayingIntent = true;
        player.applyVolume();
        deck.play().catch(() => {});
      } else if (!shouldPlay && !deck.paused) {
        suppressJamBroadcast(2000);
        player.isPlayingIntent = false;
        deck.pause();
      }
      if (appState.lyricsTrackId !== track.id && typeof fetchLyricsFor === "function") {
        fetchLyricsFor(track);
      }

      runJamDriftLock();
      updateTransportUI();
    } finally {
      jamState.applyingRemote = false;
    }
  }

  // Pre-buffer next Jam queue track & synced lyrics 15s ahead + live Jam Stage scrubber/lyric peek
  window.__jamOnPlaybackTick = (cur, total) => {
    if (!jamState.inRoom || !jamState.room) return;
    if (appState.view === "jam") {
      const sFill = $("#jam-scrub-fill");
      const sCur = $("#jam-scrub-cur");
      const sTot = $("#jam-scrub-tot");
      const peek = $("#jam-lyric-peek");
      const totSec = total > 0 ? total : Number(jamState.room.state?.playback?.track?.duration || 0);
      const pct = totSec > 0 ? Math.max(0, Math.min(100, (cur / totSec) * 100)) : 0;
      if (sFill) sFill.style.width = `${pct}%`;
      if (sCur) sCur.textContent = fmtTime(cur);
      if (sTot) sTot.textContent = totSec > 0 ? fmtTime(totSec) : "--:--";
      if (peek) {
        const lines = appState.lyricsData?.synced || [];
        const lIdx = Number(appState.activeLyricIdx);
        const lineText = lIdx >= 0 && lines[lIdx] ? (lines[lIdx].text || "") : "";
        const nextText = lineText ? `♪ ${lineText}` : (jamState.room.state?.playback?.isPlaying ? "♪ Đang đồng bộ lời bài hát..." : "♪ Tạm dừng phát đồng bộ");
        if (peek.textContent !== nextText) peek.textContent = nextText;
      }
    }
    if (total > 20 && total - cur <= 15) {
      const nextItem = (jamState.room.state?.queue || [])[0];
      const nextTrack = nextItem?.track;
      if (nextTrack && nextTrack.id && jamState.prebufferedTrackId !== nextTrack.id) {
        jamState.prebufferedTrackId = nextTrack.id;
        fetch("/api/prefetch", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ ids: [nextTrack.id] }),
        })
          .then((r) => r.json())
          .then((data) => {
            Object.assign(appState.prefetchStatuses, data.statuses || {});
            player.preloadStandbyIfReady(nextTrack);
          })
          .catch(() => {});
        fetch("/api/lyrics/prefetch", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ tracks: [{ id: nextTrack.id, title: nextTrack.title || "", artist: nextTrack.artist || "", duration: Number(nextTrack.duration || 0) }] }),
        }).catch(() => {});
      }
    }
  };

  window.__jamOnLocalPlayback = async (action, posMs) => {
    if (!jamState.inRoom || isJamSuppressed() || !jamCan("canControlPlayback")) return;
    try {
      suppressJamBroadcast(1200);
      const data = await api("/api/jam/playback", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ action, positionMs: Math.max(0, Math.round(posMs || 0)) }),
      });
      applyJamSnapshot(data);
    } catch {}
  };

  window.__jamOnLocalTrackChange = async (track, isPlaying) => {
    if (!jamState.inRoom || isJamSuppressed() || !jamCan("canControlPlayback")) return;
    if (!track || !track.id || track.source === "local") return;
    jamState.lastSyncedTrackId = track.id;
    jamState.prefetchedTrackId = track.id;
    try {
      suppressJamBroadcast(1800);
      const data = await api("/api/jam/playback", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          action: "set_track",
          track,
          isPlaying: !!isPlaying,
          positionMs: 0,
        }),
      });
      applyJamSnapshot(data);
    } catch {}
  };

  window.__jamTryNext = () => {
    if (!jamState.inRoom || isJamSuppressed()) return false;
    if (!jamCan("canControlPlayback")) {
      toast("Role của bạn chưa có quyền chuyển bài trong phòng Jam");
      return true;
    }
    const q = jamState.room?.state?.queue || [];
    if (!q.length) {
      toast("Hàng đợi chung đang trống — hãy thêm bài nhé!");
      return true;
    }
    api("/api/jam/playback", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ action: "next" }),
    })
      .then((d) => applyJamSnapshot(d))
      .catch(() => toast("Không chuyển được bài trong phòng Jam"));
    return true;
  };

  function startJamPolling() {
    stopJamPolling();
    startJamDriftLoop();
    const loop = async () => {
      if (!jamState.inRoom) return;
      if (!jamState.polling) {
        jamState.polling = true;
        try {
          const data = await api("/api/jam/state");
          applyJamSnapshot(data);
        } catch {} finally {
          jamState.polling = false;
        }
      }
      if (jamState.inRoom) {
        const pb = jamState.room?.state?.playback || {};
        const isPreparing = pb.syncPhase === "preparing";
        const isPlay = !!pb.isPlaying;
        const srvNow = Date.now() + Number(jamState.clockOffsetMs || 0);
        const waitingGo = isPlay && Number(pb.anchorServerMs || 0) > srvNow + 40;
        let interval = 2200;
        if (isPreparing || waitingGo) interval = 350;
        else if (isPlay) interval = jamState.lockedTicks >= 3 ? 1600 : 1000;
        jamState.pollTimer = setTimeout(loop, interval);
      }
    };
    jamState.pollTimer = setTimeout(loop, 1000);
  }

  function stopJamPolling() {
    stopJamDriftLoop();
    if (jamState.pollTimer) {
      clearTimeout(jamState.pollTimer);
      jamState.pollTimer = null;
    }
  }

  async function refreshJamStatus() {
    try {
      const st = await api("/api/jam/status");
      jamState.status = st;
      if (st.inRoom) {
        const data = await api("/api/jam/state");
        applyJamSnapshot(data, true);
        if (jamState.inRoom) startJamPolling();
      } else {
        updateJamIndicators();
      }
    } catch {}
  }
  window.__refreshJamStatus = refreshJamStatus;

  async function sendJamReaction(emoji) {
    if (!jamState.inRoom) return;
    spawnFloatingReaction(emoji, jamState.me?.roleColor || "#38BDF8", jamState.me?.displayName || "");
    try {
      const data = await api("/api/jam/react", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ emoji }),
      });
      // Mark latest reaction seen so our own poll doesn't double-spawn
      const rxs = data?.room?.state?.reactions || [];
      if (rxs.length) jamState.seenReactionIds.add(rxs[rxs.length - 1].id);
      applyJamSnapshot(data);
    } catch {}
  }

  function latencyBadgeInfo() {
    const absD = Math.abs(jamState.lastDriftMs || 0);
    const rtt = Number(jamState.rttMs || 0);
    const pb = jamState.room?.state?.playback;
    const sum = jamState.syncSummary || {};
    if (jamState.failedTrackId && pb?.track?.id === jamState.failedTrackId) {
      return { cls: "lag", text: "Lỗi tải bài • Bấm Thử lại" };
    }
    if (pb?.syncPhase === "preparing") {
      const rCnt = Number(sum.readyCount || 0);
      const aCnt = Math.max(1, Number(sum.activeCount || jamState.members.filter((m) => m.online).length || 1));
      const rem = sum.remainingMs ? ` (${Math.ceil(Number(sum.remainingMs) / 1000)}s)` : "";
      return { cls: "warn", text: `Chờ sẵn sàng ${rCnt}/${aCnt}${rem}` };
    }
    const srvNow = Date.now() + Number(jamState.clockOffsetMs || 0);
    if (pb?.isPlaying && Number(pb.anchorServerMs || 0) > srvNow + 40) {
      const s = ((Number(pb.anchorServerMs) - srvNow) / 1000).toFixed(1);
      return { cls: "ok", text: `Phát sau ${s}s…` };
    }
    const isBuf =
      jamState.lastDriftAction === "loading" ||
      (!!pb?.isPlaying && (player.isLoading || !player.active?.src || player.active?.readyState < 2));
    if (isBuf) return { cls: "warn", text: `Đang tải nhạc… • RTT ${rtt}ms` };
    if (absD <= 60) return { cls: "ok", text: `Khớp ${absD}ms • RTT ${rtt}ms` };
    if (absD <= 900) return { cls: "warn", text: `Tinh chỉnh ${absD}ms • RTT ${rtt}ms` };
    return { cls: "lag", text: `Đang tua ${absD}ms • RTT ${rtt}ms` };
  }

  function formatJamTime(ms) {
    try {
      const d = new Date(Number(ms || Date.now()));
      return d.toLocaleTimeString("vi-VN", { hour: "2-digit", minute: "2-digit", hour12: false });
    } catch {
      return "";
    }
  }

  function jamAvatarInner(avatarUrl, name) {
    if (window.__renderAvatarInner) return window.__renderAvatarInner(avatarUrl, name);
    return esc((name || "S").slice(0, 1).toUpperCase());
  }

  function buildVoiceStatePair() {
    const v = window.SoraJamVoice ? window.SoraJamVoice.getState() : { inVoice: false, connecting: false, muted: false, deafened: false, autoDuck: true, voiceVolume: 1.0, error: "", errorKind: "", remotePeers: [], speakingUids: new Set() };
    const myUid = jamState.me?.uid || "";
    const rawPeers = v.inVoice && v.remotePeers.length ? v.remotePeers : (jamState.voicePeers || []);
    const avatarsMap = jamState.room?.state?.memberAvatars || {};
    const peerMap = new Map();
    rawPeers.forEach((p) => p?.uid && peerMap.set(p.uid, p));
    if (v.inVoice && myUid && !peerMap.has(myUid)) {
      peerMap.set(myUid, {
        uid: myUid,
        displayName: jamState.me?.displayName || "Bạn",
        roleColor: jamState.me?.roleColor || "#94A3B8",
        avatar: avatarsMap[myUid] || appState.profileAvatar || "",
        muted: v.muted,
        deafened: v.deafened,
        speaking: v.speakingUids.has(myUid),
      });
    }
    const peers = Array.from(peerMap.values());
    const volPct = Math.round((v.voiceVolume ?? 1.0) * 100);
    const sig = `${v.inVoice ? 1 : 0}:${v.connecting ? 1 : 0}:${v.muted ? 1 : 0}:${v.deafened ? 1 : 0}:${v.autoDuck ? 1 : 0}:${volPct}:${v.errorKind || ""}:${v.error || ""}|${peers.map((p) => {
      const sp = (p.uid === myUid ? v.speakingUids.has(myUid) : (v.speakingUids.has(p.uid) || !!p.speaking)) && !p.muted && !p.deafened;
      const avLen = (p.avatar || avatarsMap[p.uid] || "").length;
      return `${p.uid}:${p.displayName || ""}:${p.roleColor || ""}:${p.muted ? 1 : 0}:${p.deafened ? 1 : 0}:${sp ? 1 : 0}:${avLen}`;
    }).join(",")}`;
    return { v, myUid, peers, volPct, avatarsMap, sig };
  }

  function renderJamVoiceMarkup(pair = null) {
    const { v, myUid, peers, volPct, avatarsMap } = pair || buildVoiceStatePair();
    const activeCount = peers.length;
    return `
      <div class="jam-voice-head">
        <div class="jam-voice-title">
          <span class="jam-voice-live-dot ${activeCount > 0 ? "on" : ""}"></span>
          <span>Kênh thoại <span class="muted-mono">(${activeCount})</span></span>
        </div>
        ${v.inVoice
          ? `<button type="button" class="jam-vbtn off" id="btn-jam-voice-leave">Rời thoại</button>`
          : `<button type="button" class="primary-btn" style="height:30px;padding:0 12px;font-size:12px" id="btn-jam-voice-join" ${v.connecting ? "disabled" : ""}>${v.connecting ? "Đang kết nối..." : "Vào thoại"}</button>`}
      </div>
      ${peers.length ? `
        <div class="jam-voice-peers">
          ${peers.map((p) => {
            const sp = (p.uid === myUid ? v.speakingUids.has(myUid) : (v.speakingUids.has(p.uid) || !!p.speaking)) && !p.muted && !p.deafened;
            const rColor = safeHex(p.roleColor, "#94A3B8");
            const av = p.avatar || avatarsMap[p.uid] || (p.uid === myUid ? appState.profileAvatar : "") || "";
            return `
              <span class="jam-voice-chip ${sp ? "speaking" : ""}">
                <span class="jam-voice-chip-av" style="--rc:${rColor}">${jamAvatarInner(av, p.displayName || "U")}</span>
                <span>${esc(p.displayName)}${p.uid === myUid ? " (Bạn)" : ""}</span>
                ${p.deafened ? `<span class="jam-voice-flag" title="Đang tắt loa">🔇</span>` : (p.muted ? `<span class="jam-voice-flag" title="Đang tắt mic">🎙✕</span>` : "")}
              </span>`;
          }).join("")}
        </div>` : `<div class="setting-desc" style="font-size:11.8px">Chưa có ai trong kênh thoại — bấm Vào thoại để nói chuyện trực tiếp.</div>`}
      ${v.inVoice ? `
        <div class="jam-voice-controls">
          <button type="button" class="jam-vbtn ${v.muted ? "off" : "on"}" id="btn-jam-voice-mute">${v.muted ? "Tắt mic" : "Mic bật"}</button>
          <button type="button" class="jam-vbtn ${v.deafened ? "off" : ""}" id="btn-jam-voice-deaf">${v.deafened ? "Tắt loa" : "Loa bật"}</button>
          <button type="button" class="jam-vbtn ${v.autoDuck ? "on" : ""}" id="btn-jam-voice-duck" title="Tự giảm nhỏ nhạc nền khi có người nói">Giảm nhạc</button>
        </div>
        <div class="jam-voice-vol-row">
          <span>Âm lượng thoại</span>
          <input type="range" id="jam-voice-vol" min="0" max="150" step="5" value="${volPct}" />
          <span class="muted-mono" id="jam-voice-vol-lbl">${volPct}%</span>
        </div>` : ""}
      ${v.error ? `
        <div class="jam-voice-err">
          <div>${esc(v.error)}</div>
          <div class="jam-voice-err-actions">
            <button type="button" class="chip-btn" id="btn-jam-voice-retry">Thử lại</button>
            ${v.errorKind === "denied" ? `<button type="button" class="chip-btn" id="btn-jam-mic-settings">Mở Cài đặt Micro</button>` : ""}
          </div>
        </div>` : ""}
    `;
  }

  function renderJamChatMarkup() {
    const msgs = jamState.messages || [];
    const myUid = jamState.me?.uid || "";
    const isHost = !!jamState.me?.isHost;
    const avatarsMap = jamState.room?.state?.memberAvatars || {};
    if (!msgs.length) {
      return `<div class="jam-empty">Chưa có tin nhắn nào. Hãy gửi lời chào phòng nghe nhé!</div>`;
    }
    return msgs.map((m, idx) => {
      const prev = idx > 0 ? msgs[idx - 1] : null;
      const sameSender = !!prev && prev.uid === m.uid;
      const within5m = sameSender && Math.abs(Number(m.sentAtMs || 0) - Number(prev.sentAtMs || 0)) <= 300000;
      const isGrouped = sameSender && within5m;
      const rColor = safeHex(m.roleColor, "#94A3B8");
      const av = m.avatar || avatarsMap[m.uid] || (m.uid === myUid ? appState.profileAvatar : "") || "";
      const canDel = isHost || m.uid === myUid;
      if (isGrouped) {
        return `
          <div class="jam-chat-msg grouped" data-mid="${esc(m.id)}">
            <div class="jam-chat-body">
              <div class="jam-chat-text"><span class="jam-chat-grouped-time">${esc(formatJamTime(m.sentAtMs))}</span>${esc(m.text)}</div>
            </div>
            ${canDel ? `<button type="button" class="jam-chat-del" data-del-mid="${esc(m.id)}" title="Xóa tin nhắn"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg></button>` : ""}
          </div>`;
      }
      return `
        <div class="jam-chat-msg" data-mid="${esc(m.id)}">
          <span class="jam-chat-av" style="--rc:${rColor}">${jamAvatarInner(av, m.displayName || "U")}</span>
          <div class="jam-chat-body">
            <div class="jam-chat-meta">
              <span class="jam-chat-author" style="--rc:${rColor}">${esc(m.displayName)}</span>
              <span class="jam-role-badge" style="--rc:${rColor}">${esc(m.roleName)}</span>
              <span class="jam-plat-tag">${m.platform === "mobile" ? "Mobile" : "PC"}</span>
              <span class="jam-chat-time">${esc(formatJamTime(m.sentAtMs))}</span>
            </div>
            <div class="jam-chat-text">${esc(m.text)}</div>
          </div>
          ${canDel ? `<button type="button" class="jam-chat-del" data-del-mid="${esc(m.id)}" title="Xóa tin nhắn"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg></button>` : ""}
        </div>`;
    }).join("");
  }

  function bindJamVoiceHandlers() {
    $("#btn-jam-voice-join")?.addEventListener("click", () => {
      window.SoraJamVoice?.join?.(jamState.me?.uid || "");
    });
    $("#btn-jam-voice-retry")?.addEventListener("click", () => {
      window.SoraJamVoice?.join?.(jamState.me?.uid || "");
    });
    $("#btn-jam-mic-settings")?.addEventListener("click", () => {
      try {
        window.open("ms-settings:privacy-microphone", "_blank");
      } catch {}
      toast("Hãy bật quyền Micro cho ứng dụng trong Windows Settings > Privacy & security > Microphone rồi bấm Thử lại.", 4800);
    });
    $("#btn-jam-voice-leave")?.addEventListener("click", () => {
      window.SoraJamVoice?.leave?.();
    });
    $("#btn-jam-voice-mute")?.addEventListener("click", () => {
      const cur = window.SoraJamVoice?.getState?.();
      window.SoraJamVoice?.setMuted?.(!cur?.muted);
    });
    $("#btn-jam-voice-deaf")?.addEventListener("click", () => {
      const cur = window.SoraJamVoice?.getState?.();
      window.SoraJamVoice?.setDeafened?.(!cur?.deafened);
    });
    $("#btn-jam-voice-duck")?.addEventListener("click", () => {
      const cur = window.SoraJamVoice?.getState?.();
      window.SoraJamVoice?.setAutoDuck?.(!cur?.autoDuck);
    });
    const volInp = $("#jam-voice-vol");
    volInp?.addEventListener("input", () => {
      const pct = Math.max(0, Math.min(150, Number(volInp.value || 100)));
      const lbl = $("#jam-voice-vol-lbl");
      if (lbl) lbl.textContent = `${pct}%`;
      window.SoraJamVoice?.setVoiceVolume?.(pct / 100);
    });
  }

  function renderJamVoiceDom() {
    const box = $("#jam-voice-box");
    if (!box) return;
    if (document.activeElement?.id === "jam-voice-vol") return;
    const pair = buildVoiceStatePair();
    if (jamState.lastVoiceSig === pair.sig && box.firstElementChild) return;
    jamState.lastVoiceSig = pair.sig;
    box.innerHTML = renderJamVoiceMarkup(pair);
    bindJamVoiceHandlers();
  }

  function bindJamChatMessageHandlers() {
    const list = $("#jam-chat-list");
    if (!list) return;
    list.querySelectorAll("[data-del-mid]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const mid = btn.dataset.delMid;
        if (!mid) return;
        try {
          const data = await api("/api/jam/chat/delete", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ messageId: mid }),
          });
          if (Array.isArray(data.messages)) jamState.messages = data.messages;
          renderJamChatListDom();
        } catch {
          toast("Không xóa được tin nhắn");
        }
      });
    });
  }

  function renderJamChatListDom() {
    const badge = $("#jam-chat-unread-badge");
    if (badge) {
      badge.textContent = String(jamState.unreadChatCount || 0);
      badge.style.display = jamState.unreadChatCount > 0 && jamState.sideTab !== "chat" ? "inline-flex" : "none";
    }
    const list = $("#jam-chat-list");
    if (!list) return;
    const msgs = jamState.messages || [];
    const avatarsMap = jamState.room?.state?.memberAvatars || {};
    const sig = msgs.map((m) => `${m.id}:${m.roleName}:${m.roleColor}:${(m.avatar || avatarsMap[m.uid] || "").length}`).join("|");
    if (jamState.lastChatSig === sig && list.firstElementChild) return;
    jamState.lastChatSig = sig;
    const nearBottom = list.scrollHeight - list.scrollTop - list.clientHeight < 48;
    list.innerHTML = renderJamChatMarkup();
    bindJamChatMessageHandlers();
    if (jamState._scrollChatBottom || nearBottom) {
      list.scrollTop = list.scrollHeight;
      jamState._scrollChatBottom = false;
    }
  }

  if (window.SoraJamVoice && !window.__jamVoiceSubscribed) {
    window.__jamVoiceSubscribed = true;
    window.SoraJamVoice.onChange(() => {
      if (jamState.inRoom && appState.view === "jam") renderJamVoiceDom();
    });
  }

  function renderJamView() {
    const stage = $("#main-stage");
    if (!stage) return;
    if (!jamState.inRoom || !jamState.room) {
      const identityLabel = jamState.status.displayName || jamState.status.guestName || "User-0000X (tự cấp)";
      const isJoin = jamState.lobbyTab !== "create";
      const curTrack = appState.queue[appState.currentIndex];
      stage.innerHTML = `
        <div class="jam-lobby-wrap">
          <div class="jam-hero">
            <div class="jam-hero-icon">
              <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M3 14v-3a9 9 0 0 1 18 0v3"/><path d="M21 15a2 2 0 0 1-2 2h-1a1.5 1.5 0 0 1-1.5-1.5v-3A1.5 1.5 0 0 1 18 11h1a2 2 0 0 1 2 2z"/><path d="M3 15a2 2 0 0 0 2 2h1a1.5 1.5 0 0 0 1.5-1.5v-3A1.5 1.5 0 0 0 6 11H5a2 2 0 0 0-2 2z"/><path d="M9.5 14v-2"/><path d="M12 15v-4"/><path d="M14.5 14v-2"/></svg>
            </div>
            <h1 class="jam-hero-title">Sora Jam</h1>
            <p class="jam-hero-sub">Nghe nhạc đồng bộ thời gian thực cùng bạn bè — không cần đăng nhập</p>
            <button type="button" class="jam-id-pill" id="btn-jam-toggle-nick" title="Bấm để đặt biệt danh">
              <span class="cloud-avatar-dot" style="width:20px;height:20px;font-size:10px">${jamAvatarInner(appState.profileAvatar || appState.cloud?.account?.avatar || "", jamState.customNickname || identityLabel)}</span>
              <span>${esc(jamState.customNickname || identityLabel)}</span>
              <span class="jam-id-edit-hint">Đổi tên</span>
            </button>
          </div>

          <div class="jam-hub-card">
            ${jamState.showNickEdit ? `
              <div class="jam-nick-drawer">
                <label for="jam-custom-name">Biệt danh trong phòng (để trống dùng ${esc(identityLabel)})</label>
                <input id="jam-custom-name" class="modal-input" maxlength="60" placeholder="Ví dụ: An, Linh, DJ Đêm..." value="${esc(jamState.customNickname || "")}" />
              </div>` : ""}

            <div class="jam-seg-bar">
              <button type="button" class="jam-seg-btn ${isJoin ? "active" : ""}" data-jam-tab="join">Vào bằng mã</button>
              <button type="button" class="jam-seg-btn ${!isJoin ? "active" : ""}" data-jam-tab="create">Tạo phòng mới</button>
            </div>

            ${isJoin ? `
              <div class="modal-field">
                <label for="jam-join-code">Mã phòng (6 ký tự)</label>
                <input id="jam-join-code" class="jam-code-input" maxlength="6" placeholder="ABCDEF" autocomplete="off" spellcheck="false" />
              </div>
              <button class="primary-btn jam-wide-btn" id="btn-jam-join">Vào phòng ngay</button>
            ` : `
              <div class="modal-field">
                <label for="jam-room-name">Tên phòng nghe chung</label>
                <input id="jam-room-name" class="modal-input" maxlength="60" value="Phòng nghe Sora" placeholder="Ví dụ: Chill đêm cuối tuần..." />
              </div>
              <label class="jam-chk-row">
                <input type="checkbox" id="jam-share-current" ${curTrack ? "checked" : "disabled"} />
                <span>Chia sẻ bài đang phát${curTrack ? `: ${esc(curTrack.title)}` : " (chưa có)"}</span>
              </label>
              <button class="primary-btn jam-wide-btn" id="btn-jam-create">Tạo phòng mới</button>
            `}
          </div>

          <div class="jam-hints-row">
            <span>Đồng bộ &lt; 300ms</span>
            <span>•</span>
            <span>Role kiểu Discord</span>
            <span>•</span>
            <span>Không cần tài khoản</span>
          </div>
        </div>
      `;

      $("#btn-jam-toggle-nick")?.addEventListener("click", () => {
        jamState.showNickEdit = !jamState.showNickEdit;
        renderJamView();
        if (jamState.showNickEdit) $("#jam-custom-name")?.focus();
      });
      $("#jam-custom-name")?.addEventListener("input", (e) => {
        jamState.customNickname = e.target.value;
      });
      stage.querySelectorAll("[data-jam-tab]").forEach((btn) => {
        btn.addEventListener("click", () => {
          jamState.lobbyTab = btn.dataset.jamTab === "create" ? "create" : "join";
          renderJamView();
        });
      });

      const codeInput = $("#jam-join-code");
      codeInput?.addEventListener("input", () => {
        codeInput.value = codeInput.value.toUpperCase().replace(/[^A-HJ-NP-Z2-9]/g, "").slice(0, 6);
      });

      const doCreate = async () => {
        const btn = $("#btn-jam-create");
        const roomName = $("#jam-room-name")?.value.trim() || "Phòng nghe Sora";
        const displayName = (jamState.customNickname || $("#jam-custom-name")?.value || "").trim() || null;
        const shareCur = !!$("#jam-share-current")?.checked;
        const cur = shareCur ? appState.queue[appState.currentIndex] : null;
        btn.disabled = true;
        btn.textContent = "Đang tạo phòng...";
        try {
          const data = await api("/api/jam/create", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({
              name: roomName,
              displayName,
              initialTrack: cur && cur.source !== "local" ? cur : null,
              positionMs: cur ? Math.round((player.active.currentTime || 0) * 1000) : 0,
              isPlaying: cur ? !player.active.paused : false,
            }),
          });
          applyJamSnapshot(data, true);
          startJamPolling();
          toast(`Đã tạo phòng ${data.room.roomCode}`);
        } catch (err) {
          toast("Không tạo được phòng Sora Jam");
          btn.disabled = false;
          btn.textContent = "Tạo phòng mới";
        }
      };

      const doJoin = async () => {
        const code = (codeInput?.value || "").trim().toUpperCase();
        if (code.length !== 6) {
          toast("Vui lòng nhập đủ 6 ký tự mã phòng");
          return;
        }
        const btn = $("#btn-jam-join");
        const displayName = (jamState.customNickname || $("#jam-custom-name")?.value || "").trim() || null;
        btn.disabled = true;
        btn.textContent = "Đang vào phòng...";
        try {
          const data = await api("/api/jam/join", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ roomCode: code, displayName }),
          });
          applyJamSnapshot(data, true);
          startJamPolling();
          toast(`Đã vào phòng ${data.room.roomCode}`);
        } catch {
          toast("Không tìm thấy phòng hoặc mã phòng không hợp lệ");
          btn.disabled = false;
          btn.textContent = "Vào phòng ngay";
        }
      };

      $("#btn-jam-create")?.addEventListener("click", doCreate);
      $("#btn-jam-join")?.addEventListener("click", doJoin);
      codeInput?.addEventListener("keydown", (e) => { if (e.key === "Enter") doJoin(); });
      return;
    }

    // Active Jam Room View
    const room = jamState.room;
    const st = room.state || {};
    const pb = st.playback || {};
    const queue = st.queue || [];
    const tr = pb.track;
    const canCtrl = jamCan("canControlPlayback");
    const canAdd = jamCan("canAddQueue");
    const canEditQ = jamCan("canEditQueue");
    const canRoles = jamCan("canManageMembers") || !!jamState.me?.isHost;
    const offsetSec = (Number(pb.lyricOffsetMs || 0) / 1000).toFixed(1);
    const lat = latencyBadgeInfo();

    // Preserve active search or chat input focus across 1s polls
    const activeSearch = document.activeElement?.id === "jam-search-input";
    const activeChat = document.activeElement?.id === "jam-chat-input";
    const prevScroll = stage.scrollTop;
    const avatarsMap = st.memberAvatars || {};
    const curDeckSec = player?.active && tr && appState.queue[appState.currentIndex]?.id === tr.id
      ? Number(player.active.currentTime || 0)
      : Math.max(0, Number(pb.anchorPositionMs || 0) / 1000);
    const totDeckSec = Number(tr?.duration || (player?.active?.duration || 0)) || 0;
    const scrubPct = totDeckSec > 0 ? Math.max(0, Math.min(100, (curDeckSec / totDeckSec) * 100)) : 0;
    const lyrLines = appState.lyricsData?.synced || [];
    const lyrIdx = Number(appState.activeLyricIdx);
    const lyrPeekText = lyrIdx >= 0 && lyrLines[lyrIdx]
      ? `♪ ${lyrLines[lyrIdx].text || ""}`
      : (pb.isPlaying ? "♪ Đang đồng bộ lời bài hát..." : "♪ Tạm dừng phát đồng bộ");

    stage.innerHTML = `
      <div class="jam-room-wrap">
        <div class="jam-room-header">
          <div class="jam-room-head-left">
            <button class="jam-code-chip" id="btn-jam-copy-code" title="Bấm để sao chép mã phòng">
              <span class="jam-code-lbl">MÃ PHÒNG</span>
              <span class="jam-code-val">${esc(room.roomCode)}</span>
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
            </button>
            <div class="jam-room-title-box">
              <h2>${esc(room.name)}</h2>
              <span class="setting-desc">${jamState.members.length} thành viên</span>
            </div>
          </div>
          <div class="jam-room-head-right">
            <span id="jam-sync-badge-el" class="jam-sync-badge ${lat.cls}"><span class="jam-sync-dot"></span>${esc(lat.text)}</span>
            <button class="danger-btn jam-leave-btn" id="btn-jam-leave">Rời phòng</button>
          </div>
        </div>

        <div class="jam-room-grid">
          <div class="jam-col-main">
            <div class="jam-deck-card jam-stage-editorial">
              <div class="jam-deck-top">
                <div class="jam-deck-cover">
                  ${(tr?.thumbnail || ytFallbackThumb(tr)) ? `<img src="${esc(tr.thumbnail || ytFallbackThumb(tr))}" alt="" onerror="if('${esc(ytFallbackThumb(tr))}' && this.src!=='${esc(ytFallbackThumb(tr))}') this.src='${esc(ytFallbackThumb(tr))}'; else this.style.visibility='hidden'" />` : `<svg width="28" height="28" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" opacity="0.4"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>`}
                </div>
                <div class="jam-deck-meta">
                  <div class="jam-deck-kicker">${
                    pb.syncPhase === "preparing"
                      ? `Đang chờ mọi người sẵn sàng (${Number(jamState.syncSummary?.readyCount || 0)}/${Math.max(1, Number(jamState.syncSummary?.activeCount || 1))})`
                      : pb.isPlaying
                      ? "Đang phát đồng bộ"
                      : "Đang tạm dừng"
                  }</div>
                  <div class="jam-deck-title">${esc(tr ? tr.title : "Chưa có bài hát nào")}</div>
                  <div class="jam-deck-artist">${esc(tr ? tr.artist : "Thêm bài hát vào hàng đợi bên dưới để bắt đầu")}</div>
                  ${
                    jamState.failedTrackId && tr?.id === jamState.failedTrackId
                      ? `<button class="chip-btn jam-retry-btn" id="btn-jam-retry-track">Không tải được bài này · Thử lại</button>`
                      : ""
                  }
                </div>
                <div class="jam-deck-controls">
                  <button class="play-btn jam-play-btn" id="btn-jam-toggle-play" ${!canCtrl || !tr ? "disabled" : ""} title="${canCtrl ? "Phát / Tạm dừng đồng bộ" : "Bạn chưa có quyền điều khiển"}">
                    ${pb.isPlaying
                      ? `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/></svg>`
                      : `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><polygon points="6 4 20 12 6 20 6 4"/></svg>`}
                  </button>
                  <button class="icon-btn subtle" id="btn-jam-next" ${!canCtrl || !queue.length ? "disabled" : ""} title="Chuyển bài tiếp theo trong hàng đợi chung">
                    <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><path d="M16 6h2v12h-2zM6 18l8.5-6L6 6z"/></svg>
                  </button>
                </div>
              </div>

              ${tr ? `
                <div class="jam-scrub-wrap">
                  <div class="jam-scrub-track"><div id="jam-scrub-fill" class="jam-scrub-fill" style="width:${scrubPct}%"></div></div>
                  <div class="jam-scrub-meta">
                    <span id="jam-scrub-cur">${fmtTime(curDeckSec)}</span>
                    <span id="jam-scrub-tot">${totDeckSec > 0 ? fmtTime(totDeckSec) : "--:--"}</span>
                  </div>
                </div>
                <div id="jam-lyric-peek" class="jam-lyric-peek">${esc(lyrPeekText)}</div>
              ` : ""}

              <div class="jam-deck-tools">
                <div class="jam-rx-bar">
                  ${JAM_REACTIONS.map((em) => `<button class="jam-rx-btn" data-jrx="${em}" title="Thả cảm xúc ${em}">${em}</button>`).join("")}
                </div>
                <button class="chip-btn jam-settings-toggle ${jamState.settingsOpen ? "active" : ""}" id="btn-jam-settings-toggle" title="Cài đặt phòng: lệch lời, trễ loa, chế độ đồng bộ">
                  <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>
                  <span>Cài đặt phòng</span>
                </button>
              </div>
              <div id="jam-settings-drawer" class="jam-settings-drawer" style="display:${jamState.settingsOpen ? "flex" : "none"}">
                <div class="jam-steppers-group">
                  <div class="jam-offset-stepper" title="Chỉnh lệch nhịp lời hát đồng bộ (-2.0s .. +2.0s)">
                    <span class="jam-tool-lbl">Lệch lời</span>
                    <button class="jam-step-btn" id="btn-jam-off-minus" ${!canCtrl ? "disabled" : ""}>−</button>
                    <span class="jam-step-val">${Number(pb.lyricOffsetMs || 0) >= 0 ? "+" : ""}${offsetSec}s</span>
                    <button class="jam-step-btn" id="btn-jam-off-plus" ${!canCtrl ? "disabled" : ""}>+</button>
                  </div>
                  <div class="jam-offset-stepper" title="Tinh chỉnh độ trễ loa/Bluetooth riêng máy này (-500ms .. +500ms)">
                    <span class="jam-tool-lbl">Trễ loa</span>
                    <button class="jam-step-btn" id="btn-jam-aoff-minus">−</button>
                    <span class="jam-step-val" id="jam-aoff-val">${jamState.audioOffsetMs >= 0 ? "+" : ""}${jamState.audioOffsetMs}ms</span>
                    <button class="jam-step-btn" id="btn-jam-aoff-plus">+</button>
                  </div>
                  ${canCtrl ? `
                    <select class="jam-sync-mode-select" id="jam-sync-mode-sel" title="Chế độ chờ sẵn sàng trước khi phát">
                      <option value="auto" ${(pb.syncMode || "auto") === "auto" ? "selected" : ""}>Đồng bộ: Tự động</option>
                      <option value="strict" ${pb.syncMode === "strict" ? "selected" : ""}>Chờ đủ 100%</option>
                      <option value="quorum" ${pb.syncMode === "quorum" ? "selected" : ""}>Quorum 80%</option>
                      <option value="live" ${pb.syncMode === "live" ? "selected" : ""}>Phát ngay (Live)</option>
                    </select>
                  ` : ""}
                </div>
              </div>
            </div>

            <div class="jam-panel">
              <div class="jam-panel-head">
                <div>
                  <h3>Hàng đợi chung <span class="muted-mono">(${queue.length})</span></h3>
                </div>
                <div class="jam-panel-actions">
                  <button class="chip-btn" id="btn-jam-add-current" ${!canAdd || !appState.queue[appState.currentIndex] ? "disabled" : ""}>+ Bài đang phát</button>
                  <button class="chip-btn" id="btn-jam-add-radio" ${!canAdd || jamState.radioBusy ? "disabled" : ""} title="${canAdd ? "Thêm 8 bài hát theo sở thích cá nhân của bạn" : "Role của bạn chưa có quyền thêm bài"}">${jamState.radioBusy ? "Đang chọn..." : "+ Radio"}</button>
                  <button class="chip-btn danger-subtle" id="btn-jam-clear-queue" ${!canEditQ || !queue.length || jamState.clearBusy ? "disabled" : ""} title="${canEditQ ? "Xóa toàn bộ hàng đợi chung" : "Role của bạn chưa có quyền sửa hàng đợi"}">Xóa sạch</button>
                </div>
              </div>
              <div class="jam-search-box">
                <input id="jam-search-input" class="modal-input jam-search-input" value="${esc(jamState.searchQuery)}" placeholder="${canAdd ? "Tìm nhanh bài hát trên YouTube Music để thêm vào phòng..." : "Role của bạn chưa có quyền thêm bài"}" ${!canAdd ? "disabled" : ""} />
                <div id="jam-search-results" class="jam-search-results" style="${jamState.searchResults.length ? "display:flex" : "display:none"}">
                  ${jamState.searchResults.slice(0, 6).map((r, i) => `
                    <div class="jam-sr-row">
                      <img src="${esc(r.thumbnail || ytFallbackThumb(r))}" alt="" onerror="this.style.visibility='hidden'" />
                      <div class="jam-sr-meta">
                        <div class="jam-sr-title">${esc(r.title)}</div>
                        <div class="jam-sr-sub">${esc(r.artist)}</div>
                      </div>
                      <button class="chip-btn" data-add-sr="${i}">+ Thêm</button>
                    </div>`).join("")}
                </div>
              </div>
              <div class="jam-queue-list">
                ${queue.length ? queue.map((item, idx) => {
                  const canRm = canEditQ || item.addedByUid === jamState.me?.uid;
                  const rColor = safeHex(item.addedByRoleColor, "#94A3B8");
                  return `
                    <div class="jam-queue-row">
                      <span class="jam-q-idx">${idx + 1}</span>
                      <img src="${esc(item.track.thumbnail || ytFallbackThumb(item.track))}" alt="" onerror="this.style.visibility='hidden'" />
                      <div class="jam-q-meta">
                        <div class="jam-q-title">${esc(item.track.title)}</div>
                        <div class="jam-q-sub">
                          <span>${esc(item.track.artist)}</span>
                          <span class="jam-q-sep">•</span>
                          <span>Thêm bởi ${esc(item.addedByName)}</span>
                          <span class="jam-role-badge" style="--rc:${rColor}">${esc(item.addedByRoleName)}</span>
                        </div>
                      </div>
                      ${canRm ? `<button class="icon-btn subtle jam-rm-btn" data-rm-qid="${esc(item.queueId)}" title="Xóa khỏi hàng đợi"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg></button>` : ""}
                    </div>`;
                }).join("") : `<div class="jam-empty">Chưa có bài tiếp theo. Tìm bài hát hoặc bấm "+ Thêm bài đang phát".</div>`}
              </div>
            </div>
          </div>

          <div class="jam-col-side">
            <div id="jam-voice-box" class="jam-panel jam-voice-card">
              ${renderJamVoiceMarkup()}
            </div>

            <div class="jam-panel">
              <div class="jam-side-tabs">
                <button type="button" class="jam-side-tab ${jamState.sideTab !== "members" ? "active" : ""}" data-jam-stab="chat">
                  <span>Chat phòng</span>
                  <span id="jam-chat-unread-badge" class="jam-unread-badge" style="${jamState.unreadChatCount > 0 && jamState.sideTab !== "chat" ? "display:inline-flex" : "display:none"}">${jamState.unreadChatCount}</span>
                </button>
                <button type="button" class="jam-side-tab ${jamState.sideTab === "members" ? "active" : ""}" data-jam-stab="members">
                  <span>Thành viên (${jamState.members.length})</span>
                </button>
              </div>

              ${jamState.sideTab !== "members" ? `
                <div id="jam-chat-list" class="jam-chat-list">${renderJamChatMarkup()}</div>
                <form id="jam-chat-form" class="jam-chat-form" autocomplete="off">
                  <input id="jam-chat-input" class="modal-input jam-chat-input" maxlength="500" value="${esc(jamState.chatDraft)}" placeholder="Nhắn tin trong phòng..." />
                  <button type="submit" class="primary-btn jam-chat-send" id="btn-jam-chat-send" ${jamState.chatSending ? "disabled" : ""}>Gửi</button>
                </form>
              ` : `
                <div class="jam-panel-head" style="margin-bottom:8px">
                  <h3>Thành viên <span class="muted-mono">(${jamState.members.length})</span></h3>
                  <button class="chip-btn" id="btn-jam-roles">${canRoles ? "Quản lý Role (Discord)" : "Xem Role"}</button>
                </div>
                <div class="jam-members-list">
                  ${jamState.members.map((m) => {
                    const rColor = safeHex(m.roleColor, "#94A3B8");
                    const av = m.avatar || avatarsMap[m.uid] || (m.isMe ? appState.profileAvatar : "") || "";
                    return `
                      <div class="jam-member-row">
                        <span class="jam-member-avatar" style="--rc:${rColor}">${jamAvatarInner(av, m.displayName || "U")}</span>
                        <div class="jam-member-meta">
                          <div class="jam-member-name">
                            <span>${esc(m.displayName)}</span>
                            ${m.isMe ? `<span class="jam-you-tag">Bạn</span>` : ""}
                          </div>
                          <div class="jam-member-sub">
                            <span class="jam-role-badge" style="--rc:${rColor}">${esc(m.roleName)}</span>
                            <span class="jam-plat-tag">${m.platform === "mobile" ? "Mobile" : "PC"}</span>
                          </div>
                        </div>
                        ${(() => {
                          if (pb.syncPhase === "preparing" && m.online) {
                            const rSt = (pb.readyMap || {})[m.uid] || "b";
                            const lbl = rSt === "r" ? "Sẵn sàng" : rSt === "f" ? "Lỗi tải" : "Đang tải…";
                            const cls = rSt === "r" ? "ready" : rSt === "f" ? "fail" : "loading";
                            return `<span class="jam-ready-chip ${cls}" title="${lbl}">${lbl}</span>`;
                          }
                          return `<span class="jam-online-dot ${m.online ? "on" : ""}" title="${m.online ? "Đang trực tuyến" : "Tạm vắng"}"></span>`;
                        })()}
                      </div>`;
                  }).join("")}
                </div>
              `}
            </div>
          </div>
        </div>
      </div>
    `;

    stage.scrollTop = prevScroll;
    if (activeSearch) {
      const inp = $("#jam-search-input");
      if (inp) {
        inp.focus();
        inp.setSelectionRange(inp.value.length, inp.value.length);
      }
    } else if (activeChat) {
      const cinp = $("#jam-chat-input");
      if (cinp) {
        cinp.focus();
        cinp.setSelectionRange(cinp.value.length, cinp.value.length);
      }
    }

    $("#btn-jam-copy-code")?.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(room.roomCode);
        toast(`Đã sao chép mã phòng ${room.roomCode}`);
      } catch {
        toast(`Mã phòng: ${room.roomCode}`);
      }
    });
    $("#btn-jam-leave")?.addEventListener("click", async () => {
      stopJamPolling();
      await window.SoraJamVoice?.leave?.();
      await api("/api/jam/leave", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({}) }).catch(() => {});
      jamState.inRoom = false;
      jamState.room = null;
      jamState.members = [];
      jamState.me = null;
      resetJamTransientState();
      const rxLayer = $("#jam-reaction-layer");
      if (rxLayer) rxLayer.innerHTML = "";
      updateJamIndicators();
      renderJamView();
      toast("Đã rời phòng Sora Jam");
    });
    $("#btn-jam-toggle-play")?.addEventListener("click", async () => {
      const act = pb.isPlaying ? "pause" : "play";
      try {
        const data = await api("/api/jam/playback", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ action: act, positionMs: Math.round((player.active.currentTime || 0) * 1000) }),
        });
        applyJamSnapshot(data);
      } catch {
        toast("Không điều khiển được phòng Jam");
      }
    });
    $("#btn-jam-next")?.addEventListener("click", () => window.__jamTryNext?.());

    const stepOffset = async (deltaMs) => {
      const next = Math.max(-2000, Math.min(2000, Number(pb.lyricOffsetMs || 0) + deltaMs));
      try {
        const data = await api("/api/jam/playback", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ action: "set_offset", lyricOffsetMs: next }),
        });
        applyJamSnapshot(data);
      } catch {
        toast("Không chỉnh được độ lệch lời");
      }
    };
    $("#btn-jam-off-minus")?.addEventListener("click", () => stepOffset(-200));
    $("#btn-jam-off-plus")?.addEventListener("click", () => stepOffset(200));

    const stepAudioOffset = (deltaMs) => {
      jamState.audioOffsetMs = clampAudioOffsetMs(Number(jamState.audioOffsetMs || 0) + deltaMs);
      try {
        localStorage.setItem("sora_jam_audio_offset_ms", String(jamState.audioOffsetMs));
      } catch {}
      const valEl = $("#jam-aoff-val");
      if (valEl) valEl.textContent = `${jamState.audioOffsetMs >= 0 ? "+" : ""}${jamState.audioOffsetMs}ms`;
      runJamDriftLock();
    };
    $("#btn-jam-aoff-minus")?.addEventListener("click", () => stepAudioOffset(-25));
    $("#btn-jam-aoff-plus")?.addEventListener("click", () => stepAudioOffset(25));

    $("#btn-jam-settings-toggle")?.addEventListener("click", () => {
      jamState.settingsOpen = !jamState.settingsOpen;
      const drawer = $("#jam-settings-drawer");
      const btn = $("#btn-jam-settings-toggle");
      if (drawer) drawer.style.display = jamState.settingsOpen ? "flex" : "none";
      btn?.classList.toggle("active", jamState.settingsOpen);
    });

    $("#jam-sync-mode-sel")?.addEventListener("change", async (e) => {
      const mode = e.target.value;
      try {
        const data = await api("/api/jam/sync/mode", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ mode }),
        });
        applyJamSnapshot(data);
        toast("Đã cập nhật chế độ đồng bộ phòng Jam");
      } catch {
        toast("Không đổi được chế độ đồng bộ");
      }
    });

    $("#btn-jam-retry-track")?.addEventListener("click", () => {
      const pb = jamState.room?.state?.playback;
      const curTr = pb?.track;
      if (!curTr) return;
      const isPreparing = pb?.syncPhase === "preparing";
      jamState.failedTrackId = "";
      jamState.reportedEpoch = "";
      jamState.reportedStatus = "";
      jamState.loadingTrackId = curTr.id;
      suppressJamBroadcast(3500);
      const qIdx = Math.max(0, appState.currentIndex);
      player.loadAndPlay(qIdx, { autoplay: !isPreparing && !!pb?.isPlaying, refresh: true });
      if (isPreparing && pb?.trackEpoch) {
        reportJamReady(pb.trackEpoch, "b");
        const dk = player.active;
        const tok = player.playToken;
        if (dk) {
          dk.addEventListener("canplay", () => {
            if (player.playToken === tok) reportJamReady(pb.trackEpoch, "r");
          }, { once: true });
          dk.addEventListener("error", () => {
            if (player.playToken === tok) {
              jamState.failedTrackId = curTr.id;
              reportJamReady(pb.trackEpoch, "f");
              if (appState.view === "jam") renderJamView();
            }
          }, { once: true });
        }
      }
      renderJamView();
    });

    stage.querySelectorAll(".jam-rx-btn[data-jrx]").forEach((b) => {
      b.addEventListener("click", () => sendJamReaction(b.dataset.jrx));
    });

    $("#btn-jam-add-current")?.addEventListener("click", async () => {
      const cur = appState.queue[appState.currentIndex];
      if (!cur || cur.source === "local") {
        toast("Chỉ hỗ trợ thêm bài hát YouTube/YouTube Music vào Jam");
        return;
      }
      try {
        const data = await api("/api/jam/queue/add", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ track: cur }),
        });
        applyJamSnapshot(data);
        toast(`Đã thêm "${cur.title}" vào hàng đợi chung`);
      } catch {
        toast("Không thêm được bài vào hàng đợi");
      }
    });

    $("#btn-jam-add-radio")?.addEventListener("click", async () => {
      if (!canAdd) {
        toast("Role của bạn chưa có quyền thêm bài vào hàng đợi chung");
        return;
      }
      if (jamState.radioBusy) return;
      jamState.radioBusy = true;
      const btn = $("#btn-jam-add-radio");
      if (btn) { btn.disabled = true; btn.textContent = "Đang chọn..."; }
      try {
        const seed = pb.track || appState.queue[appState.currentIndex] || null;
        const data = await api("/api/jam/queue/radio", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ seedTrack: seed, count: 8 }),
        });
        applyJamSnapshot(data);
        const cnt = Number(data.addedCount || 0);
        toast(cnt > 0 ? `Đã thêm ${cnt} bài theo gu của bạn vào hàng đợi chung` : "Không tìm thấy thêm bài mới phù hợp");
      } catch (err) {
        toast(err?.message || "Không thêm được Radio theo gu của bạn");
      } finally {
        jamState.radioBusy = false;
        const b2 = $("#btn-jam-add-radio");
        if (b2) { b2.disabled = !jamCan("canAddQueue"); b2.textContent = "+ Radio"; }
      }
    });

    $("#btn-jam-clear-queue")?.addEventListener("click", async () => {
      if (!canEditQ) {
        toast("Role của bạn chưa có quyền xóa hàng đợi chung");
        return;
      }
      if (queue.length > 1 && !confirm(`Xóa sạch ${queue.length} bài trong hàng đợi chung?`)) return;
      if (jamState.clearBusy) return;
      jamState.clearBusy = true;
      try {
        const data = await api("/api/jam/queue/clear", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: "{}",
        });
        applyJamSnapshot(data);
        toast("Đã xóa sạch hàng đợi chung");
      } catch (err) {
        toast(err?.message || "Không xóa được hàng đợi chung");
      } finally {
        jamState.clearBusy = false;
      }
    });

    if (!window.__jamSearchOutsideBound) {
      window.__jamSearchOutsideBound = true;
      document.addEventListener("click", (e) => {
        if (!e.target.closest(".jam-search-box")) {
          const box = $("#jam-search-results");
          if (box && box.style.display !== "none") box.style.display = "none";
        }
      });
    }

    const srInp = $("#jam-search-input");
    srInp?.addEventListener("input", () => {
      jamState.searchQuery = srInp.value;
      clearTimeout(jamState.searchTimer);
      jamState.searchSeq = (jamState.searchSeq || 0) + 1;
      const mySeq = jamState.searchSeq;
      const q = srInp.value.trim();
      if (!q) {
        jamState.searchResults = [];
        const box = $("#jam-search-results");
        if (box) box.style.display = "none";
        return;
      }
      jamState.searchTimer = setTimeout(async () => {
        try {
          const res = await api(`/api/search?q=${encodeURIComponent(q)}&filter=songs`);
          if (mySeq !== jamState.searchSeq || appState.view !== "jam") return;
          jamState.searchResults = (res.items || []).filter((x) => x && x.id);
          const box = $("#jam-search-results");
          if (box) {
            box.innerHTML = jamState.searchResults.slice(0, 6).map((r, i) => `
              <div class="jam-sr-row">
                <img src="${esc(r.thumbnail || ytFallbackThumb(r))}" alt="" onerror="this.style.visibility='hidden'" />
                <div class="jam-sr-meta">
                  <div class="jam-sr-title">${esc(r.title)}</div>
                  <div class="jam-sr-sub">${esc(r.artist)}</div>
                </div>
                <button class="chip-btn" data-add-sr="${i}">+ Thêm</button>
              </div>`).join("");
            box.style.display = jamState.searchResults.length ? "flex" : "none";
            box.querySelectorAll("[data-add-sr]").forEach((btn) => {
              btn.addEventListener("click", async () => {
                const item = jamState.searchResults[Number(btn.dataset.addSr)];
                if (!item) return;
                try {
                  const data = await api("/api/jam/queue/add", {
                    method: "POST",
                    headers: { "Content-Type": "application/json" },
                    body: JSON.stringify({ track: item }),
                  });
                  jamState.searchResults = [];
                  jamState.searchQuery = "";
                  applyJamSnapshot(data);
                  toast(`Đã thêm "${item.title}" vào hàng đợi phòng`);
                } catch { toast("Không thêm được bài hát vào phòng"); }
              });
            });
          } else {
            renderJamView();
          }
        } catch {}
      }, 320);
    });

    stage.querySelectorAll("[data-add-sr]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const item = jamState.searchResults[Number(btn.dataset.addSr)];
        if (!item) return;
        try {
          const data = await api("/api/jam/queue/add", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ track: item }),
          });
          jamState.searchQuery = "";
          jamState.searchResults = [];
          applyJamSnapshot(data);
          toast(`Đã thêm "${item.title}"`);
        } catch {
          toast("Không thêm được bài hát");
        }
      });
    });

    stage.querySelectorAll("[data-rm-qid]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        try {
          const data = await api("/api/jam/queue/remove", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ queueId: btn.dataset.rmQid }),
          });
          applyJamSnapshot(data);
        } catch {
          toast("Không xóa được bài khỏi hàng đợi");
        }
      });
    });

    $("#btn-jam-roles")?.addEventListener("click", openJamRolesModal);

    bindJamVoiceHandlers();
    bindJamChatMessageHandlers();
    const chatList = $("#jam-chat-list");
    if (chatList) chatList.scrollTop = chatList.scrollHeight;

    stage.querySelectorAll("[data-jam-stab]").forEach((btn) => {
      btn.addEventListener("click", () => {
        jamState.sideTab = btn.dataset.jamStab === "members" ? "members" : "chat";
        if (jamState.sideTab === "chat") {
          jamState.unreadChatCount = 0;
          jamState._scrollChatBottom = true;
        }
        renderJamView();
      });
    });

    const chatInp = $("#jam-chat-input");
    chatInp?.addEventListener("input", () => {
      jamState.chatDraft = chatInp.value;
    });
    $("#jam-chat-form")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const txt = (chatInp?.value || jamState.chatDraft || "").trim();
      if (!txt || jamState.chatSending) return;
      jamState.chatSending = true;
      const sendBtn = $("#btn-jam-chat-send");
      if (sendBtn) sendBtn.disabled = true;
      try {
        const data = await api("/api/jam/chat", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ text: txt }),
        });
        jamState.chatDraft = "";
        if (chatInp) chatInp.value = "";
        if (Array.isArray(data.messages)) jamState.messages = data.messages;
        jamState._scrollChatBottom = true;
        renderJamChatListDom();
      } catch (err) {
        toast(err?.message || "Không gửi được tin nhắn");
      } finally {
        jamState.chatSending = false;
        if (sendBtn) sendBtn.disabled = false;
        chatInp?.focus();
      }
    });
  }
  window.__renderJamView = renderJamView;

  function openJamRolesModal() {
    const backdrop = $("#app-modal-backdrop");
    const card = $("#app-modal");
    if (!backdrop || !card || !jamState.room) return;
    const isHost = !!jamState.me?.isHost;
    const canManage = jamCan("canManageMembers") || isHost;
    let editingId = jamState.roleEditorId || (jamState.room.state?.roles?.[0]?.id) || "new";

    const renderModal = () => {
      const roles = jamState.room?.state?.roles || [];
      const curRole = editingId === "new" ? null : roles.find((r) => r.id === editingId) || roles[0];
      if (!curRole && editingId !== "new") editingId = "new";
      const formName = curRole ? curRole.name : "";
      const formColor = curRole ? safeHex(curRole.color, "#38BDF8") : "#38BDF8";
      const perms = curRole ? (curRole.permissions || {}) : { canControlPlayback: false, canAddQueue: true, canEditQueue: false, canManageMembers: false };
      const isSys = !!curRole?.isSystem;

      card.classList.add("jam-roles-modal");
      card.innerHTML = `
        <div class="modal-header">
          <div>
            <h3>Quản lý Role (Discord)</h3>
            <div class="setting-desc">Phân quyền linh hoạt &amp; chọn màu badge cho thành viên (${roles.length}/10 role)</div>
          </div>
          <button class="icon-btn subtle" id="appm-close" title="Đóng"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg></button>
        </div>
        <div class="jam-roles-layout">
          <div class="jam-roles-sidebar">
            ${roles.map((r) => `
              <button class="jam-role-item ${editingId === r.id ? "active" : ""}" data-select-role="${esc(r.id)}">
                <span class="jam-role-dot" style="background:${safeHex(r.color)}"></span>
                <span class="jam-role-iname">${esc(r.name)}</span>
              </button>`).join("")}
            ${canManage && roles.length < 10 ? `<button class="jam-role-item new ${editingId === "new" ? "active" : ""}" data-select-role="new">+ Tạo Role mới</button>` : ""}
          </div>
          <div class="jam-roles-editor">
            <div class="modal-field">
              <label for="jr-name">Tên role</label>
              <input id="jr-name" class="modal-input" maxlength="32" value="${esc(formName)}" placeholder="Ví dụ: DJ, VIP, Moderator..." ${!canManage ? "disabled" : ""} />
            </div>
            <div class="modal-field">
              <label>Màu badge Discord</label>
              <div class="jam-swatch-grid">
                ${DISCORD_COLORS.map((c) => `<button type="button" class="jam-swatch ${formColor === c ? "active" : ""}" data-color="${c}" style="background:${c}" title="${c}" ${!canManage ? "disabled" : ""}></button>`).join("")}
              </div>
              <div class="jam-hex-row">
                <span class="jam-hex-preview" id="jr-color-preview" style="background:${formColor}"></span>
                <input id="jr-hex" class="modal-input jam-hex-input" maxlength="7" value="${formColor}" placeholder="#38BDF8" ${!canManage ? "disabled" : ""} />
                <span class="jam-role-badge" id="jr-badge-preview" style="--rc:${formColor}">${esc(formName || "Xem trước")}</span>
              </div>
            </div>
            <div class="jam-perms-list">
              ${[
                ["canControlPlayback", "Điều khiển phát nhạc", "Play, Pause, Tua, Chuyển bài & Chỉnh lệch lời"],
                ["canAddQueue", "Thêm bài vào hàng đợi", "Tìm và đẩy bài mới vào danh sách chung"],
                ["canEditQueue", "Chỉnh sửa / Xóa hàng đợi", "Xóa bài do thành viên khác thêm"],
                ["canManageMembers", "Quản lý thành viên & Role", "Tạo/sửa role và mời thành viên rời phòng"],
              ].map(([k, title, desc]) => `
                <div class="setting-row jam-perm-row">
                  <div>
                    <div style="font-size:12.5px;font-weight:600">${title}</div>
                    <div class="setting-desc">${desc}</div>
                  </div>
                  <label class="switch"><input type="checkbox" data-perm="${k}" ${perms[k] ? "checked" : ""} ${!canManage || (curRole?.id === "host") ? "disabled" : ""} /><span class="switch-slider"></span></label>
                </div>`).join("")}
            </div>
            ${canManage ? `
              <div class="jam-role-actions">
                ${curRole && !isSys ? `<button class="danger-btn" id="jr-delete-btn">Xóa role</button>` : `<span></span>`}
                <button class="primary-btn" id="jr-save-btn">${curRole ? "Lưu role" : "Tạo role"}</button>
              </div>` : ""}
          </div>
        </div>
        <div class="jam-roles-members">
          <div class="taste-label" style="margin-bottom:8px">Gán role &amp; quản lý thành viên</div>
          <div class="jam-rm-list">
            ${jamState.members.map((m) => `
              <div class="jam-rm-row">
                <div class="jam-rm-name">
                  <span class="jam-role-dot" style="background:${safeHex(m.roleColor)}"></span>
                  <span>${esc(m.displayName)}</span>
                  ${m.isHost ? `<span class="jam-you-tag">Chủ phòng</span>` : ""}
                </div>
                <div class="jam-rm-controls">
                  <select class="jam-role-select" data-assign-uid="${esc(m.uid)}" ${!isHost || m.isHost ? "disabled" : ""}>
                    ${roles.map((r) => `<option value="${esc(r.id)}" ${m.roleId === r.id ? "selected" : ""}>${esc(r.name)}</option>`).join("")}
                  </select>
                  ${canManage && !m.isHost && !m.isMe ? `<button class="chip-btn danger-subtle" data-kick-uid="${esc(m.uid)}">Kick</button>` : ""}
                </div>
              </div>`).join("")}
          </div>
        </div>
      `;

      card.querySelector("#appm-close")?.addEventListener("click", () => {
        card.classList.remove("jam-roles-modal");
        closeAppModal();
      });
      card.querySelectorAll("[data-select-role]").forEach((btn) => {
        btn.addEventListener("click", () => {
          editingId = btn.dataset.selectRole;
          jamState.roleEditorId = editingId;
          renderModal();
        });
      });

      const nameInp = card.querySelector("#jr-name");
      const hexInp = card.querySelector("#jr-hex");
      const previewDot = card.querySelector("#jr-color-preview");
      const badgePrev = card.querySelector("#jr-badge-preview");
      const syncPreview = (col) => {
        const clean = safeHex(col, formColor);
        if (previewDot) previewDot.style.background = clean;
        if (badgePrev) {
          badgePrev.style.setProperty("--rc", clean);
          badgePrev.textContent = nameInp?.value.trim() || "Xem trước";
        }
        card.querySelectorAll(".jam-swatch").forEach((sw) => sw.classList.toggle("active", sw.dataset.color === clean));
      };
      nameInp?.addEventListener("input", () => syncPreview(hexInp?.value));
      hexInp?.addEventListener("input", () => syncPreview(hexInp.value));
      card.querySelectorAll(".jam-swatch").forEach((sw) => {
        sw.addEventListener("click", () => {
          if (hexInp) hexInp.value = sw.dataset.color;
          syncPreview(sw.dataset.color);
        });
      });

      card.querySelector("#jr-save-btn")?.addEventListener("click", async () => {
        const name = (nameInp?.value || "").trim();
        const color = (hexInp?.value || "").trim().toUpperCase();
        if (!name) { toast("Vui lòng nhập tên role"); return; }
        if (!/^#[0-9A-F]{6}$/.test(color)) { toast("Mã màu hex không hợp lệ"); return; }
        const permissions = {};
        card.querySelectorAll("[data-perm]").forEach((chk) => { permissions[chk.dataset.perm] = !!chk.checked; });
        try {
          const data = curRole
            ? await api("/api/jam/roles", { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ id: curRole.id, name, color, permissions }) })
            : await api("/api/jam/roles", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ name, color, permissions }) });
          applyJamSnapshot(data);
          if (!curRole) {
            const added = (data.room?.state?.roles || []).slice(-1)[0];
            if (added) editingId = added.id;
          }
          toast(curRole ? "Đã cập nhật role" : "Đã tạo role mới");
          renderModal();
        } catch {
          toast("Không lưu được role");
        }
      });

      card.querySelector("#jr-delete-btn")?.addEventListener("click", async () => {
        if (!curRole || curRole.isSystem) return;
        try {
          const data = await api(`/api/jam/roles?id=${encodeURIComponent(curRole.id)}`, { method: "DELETE" });
          applyJamSnapshot(data);
          editingId = "host";
          toast("Đã xóa role");
          renderModal();
        } catch {
          toast("Không xóa được role");
        }
      });

      card.querySelectorAll("[data-assign-uid]").forEach((sel) => {
        sel.addEventListener("change", async () => {
          try {
            const data = await api("/api/jam/members/role", {
              method: "POST",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({ uid: sel.dataset.assignUid, roleId: sel.value }),
            });
            applyJamSnapshot(data);
            toast("Đã cập nhật role thành viên");
            renderModal();
          } catch {
            toast("Chỉ Chủ phòng mới có thể đổi role thành viên");
            renderModal();
          }
        });
      });

      card.querySelectorAll("[data-kick-uid]").forEach((btn) => {
        btn.addEventListener("click", async () => {
          try {
            const data = await api("/api/jam/members/kick", {
              method: "POST",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({ uid: btn.dataset.kickUid }),
            });
            applyJamSnapshot(data);
            toast("Đã mời thành viên rời phòng");
            renderModal();
          } catch {
            toast("Không thể kick thành viên này");
          }
        });
      });
    };

    renderModal();
    backdrop.style.display = "flex";
  }

  window.__closeAllPopups = () => {
    hideContextMenu();
    closeDspModal();
    $("#app-modal")?.classList.remove("jam-roles-modal");
    closeAppModal();
    $("#sora-cloud-modal")?.remove();
    const tp = $("#theme-popover");
    if (tp) tp.style.display = "none";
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
    $("#dsp-modal-backdrop")?.addEventListener("click", (e) => {
      if (e.target.id === "dsp-modal-backdrop") closeDspModal();
    });
    $("#app-modal-backdrop")?.addEventListener("click", (e) => {
      if (e.target.id === "app-modal-backdrop") {
        $("#app-modal")?.classList.remove("jam-roles-modal");
        closeAppModal();
      }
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

    // Frameless Mini-Player controls & native window dragging
    $("#btn-mini-toggle")?.addEventListener("click", () => toggleMiniPlayer());
    $("#mini-btn-expand")?.addEventListener("click", () => toggleMiniPlayer(false));
    $("#mini-shell-art-wrap")?.addEventListener("click", () => toggleMiniPlayer(false));
    $("#mini-shell-body")?.addEventListener("mousedown", (e) => {
      if (e.button !== 0) return;
      if (e.target.closest("button, #mini-shell-art-wrap, #mini-shell-progress")) return;
      e.preventDefault();
      window.pywebview?.api?.start_window_drag?.();
    });
    const hideToTray = () => {
      if (window.pywebview?.api?.hide_to_tray) window.pywebview.api.hide_to_tray();
      else toast("Tính năng khay hệ thống hoạt động trên app Desktop");
    };
    $("#btn-tray-hide")?.addEventListener("click", hideToTray);
    $("#mini-btn-tray")?.addEventListener("click", hideToTray);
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
    $("#jam-player-pill")?.addEventListener("click", () => navigate("jam"));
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
