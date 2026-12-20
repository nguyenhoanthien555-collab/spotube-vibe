/* Sora — Dual-Deck Gapless Audio Engine & Standalone Desktop UI */

const $ = (sel) => document.querySelector(sel);
const $$ = (sel) => Array.from(document.querySelectorAll(sel));

const fmtTime = (sec) => {
  if (!isFinite(sec) || sec < 0) return "00:00";
  const s = Math.floor(sec);
  const m = Math.floor(s / 60);
  const r = s % 60;
  return `${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
};

const esc = (s) =>
  String(s || "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");

function toast(msg, ms = 1800) {
  const root = $("#toast-root");
  if (!root) return;
  while (root.firstChild) root.firstChild.remove();
  const el = document.createElement("div");
  el.className = "toast";
  el.textContent = msg;
  root.appendChild(el);
  setTimeout(() => {
    el.style.opacity = "0";
    el.style.transform = "translateY(-6px)";
    el.style.transition = "all 180ms ease";
    setTimeout(() => el.remove(), 200);
  }, ms);
}

async function api(url, opts = {}) {
  const res = await fetch(url, opts);
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}

function ytFallbackThumb(track) {
  if (!track || !track.id || track.source === "local" || String(track.id).startsWith("local::")) return "";
  return `https://i.ytimg.com/vi/${encodeURIComponent(track.id)}/hqdefault.jpg`;
}

function setImgWithFallback(imgEl, track, onReady) {
  if (!imgEl || !track) return;
  const primary = track.thumbnail || ytFallbackThumb(track);
  const fallback = ytFallbackThumb(track);
  if (!primary) {
    imgEl.src = "";
    return;
  }
  const fbTok = String(Date.now()) + Math.random().toString(36).slice(2, 6);
  imgEl.dataset.fbTok = fbTok;
  if (imgEl._fbTimer) {
    clearTimeout(imgEl._fbTimer);
    imgEl._fbTimer = null;
  }
  let settled = false;
  const useFallback = () => {
    if (settled || imgEl.dataset.fbTok !== fbTok) return;
    settled = true;
    if (fallback && imgEl.src !== fallback) {
      imgEl.src = fallback;
    }
  };
  imgEl.onload = () => {
    if (imgEl.dataset.fbTok !== fbTok) return;
    settled = true;
    if (imgEl._fbTimer) {
      clearTimeout(imgEl._fbTimer);
      imgEl._fbTimer = null;
    }
    if (onReady) onReady(imgEl.src);
  };
  imgEl.onerror = useFallback;
  imgEl.src = primary;
  // If yt3.googleusercontent.com stalls >2.2s on ISP, switch automatically to fast i.ytimg.com!
  if (fallback && primary !== fallback) {
    imgEl._fbTimer = setTimeout(() => {
      imgEl._fbTimer = null;
      if (!settled && imgEl.dataset.fbTok === fbTok && (!imgEl.complete || imgEl.naturalWidth === 0)) useFallback();
    }, 2200);
  }
}

function streamUrlFor(track, refresh = false) {
  if (!track) return "";
  if (track.source === "local" || String(track.id).startsWith("local::")) {
    const p = track.path || String(track.id).replace(/^local::/, "");
    return `/api/local-stream?path=${encodeURIComponent(p)}`;
  }
  const params = new URLSearchParams();
  if (refresh) params.set("refresh", "1");
  if (track.title) params.set("title", String(track.title).slice(0, 140));
  if (track.artist) params.set("artist", String(track.artist).slice(0, 120));
  if (Number(track.duration) > 0) params.set("duration", String(Math.round(Number(track.duration))));
  const qs = params.toString();
  return `/api/stream/${encodeURIComponent(track.id)}${qs ? `?${qs}` : ""}`;
}

/* ==========================================================================
   APP STATE
   ========================================================================== */
const appState = {
  queue: [],
  currentIndex: 0,
  volume: 0.85,
  muted: false,
  shuffle: false,
  repeat: "off", // off | all | one
  endlessPlayback: true,
  prefetchCount: 2,
  likedIds: new Set(),
  authenticated: false,
  cache: { count: 0, sizeMb: 0, maxMb: 1500 },
  prefetchStatuses: {},

  view: "nowplaying",
  viewParam: null,
  history: [],
  historyPos: -1,

  lyricsMode: "synced", // synced | plain | search
  lyricsTrackId: null,
  lyricsData: { synced: [], plain: "", source: "", offset: 0 },
  lyricsBilingual: "off", // off | vi | roman | en
  tasteGenres: [],
  tasteExplore: 35,
  lyricsSubLines: [],
  lyricsSubLoading: false,
  lyricsSearchResults: [],
  activeLyricIdx: -1,
  miniPlayerOpen: false,

  audioDsp: {
    crossfadeSec: 0,
    normalize: false,
    eqPreset: "flat",
    eqBands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    speed: 1.0,
    preservePitch: true,
    reverb: 0,
    visualizer: "both",
  },
  desktop: {
    closeToTray: false,
    discordRpc: true,
    discordClientId: "",
    offlineMode: false,
  },
  recentTracks: [],
  downloadsTab: "downloads", // downloads | offline
  statsPeriod: "week",
  discordStatus: { enabled: true, connected: false, error: "" },
  profileAvatar: "",
  cloud: { signedIn: false, account: null, syncing: false, lastError: "", ytmAuthenticated: false },
  _cloudPollTimer: null,
  _mediaPosSentAt: 0,

  searchQuery: "",
  searchFilter: "songs",
  searchResults: [],
  homeSections: null,
  loadingRadio: false,
  radioSeedTrack: null,
  theme: "obsidian",
  themeCustom: {
    blur: 6,
    dim: 58,
    customPath: "",
    accent: "#38bdf8",
    accent2: "#a78bfa",
    bgTint: "#0b1120",
    glow: "56, 189, 248",
  },
  themeCategory: "all",
  animeThemesData: null,
  animeThemesLoading: false,
  animeFolderFilter: "all",
  animeSearchQuery: "",
  animeVisibleCount: 24,
  appVersion: "1.11.3",
  updateInfo: null,
  updatingNow: false,
  lastUpdateCheckAt: 0,
};

const THEME_CATEGORIES = [
  { id: "all", label: "Tất cả (22)" },
  { id: "glass", label: "Glass & Aurora" },
  { id: "dark", label: "Dark & Hi-Fi" },
  { id: "3d", label: "3D & Nghệ thuật" },
  { id: "light", label: "Sáng & Editorial" },
  { id: "anime", label: "Anime / Japanese" },
];

const THEMES = [
  {
    id: "obsidian",
    cat: "dark",
    tone: "dark",
    name: "Obsidian Dark",
    shortName: "Obsidian",
    desc: "Màu đen sâu mặc định, tối giản chuẩn studio",
    swatch: "linear-gradient(135deg, #0b0b0d 0%, #1c1c24 100%)",
    dot: "#22c55e",
  },
  {
    id: "liquid-glass",
    cat: "glass",
    tone: "dark",
    name: "Liquid Glass",
    shortName: "Liquid Glass",
    desc: "Kính lỏng trong suốt iOS/VisionOS, viền sáng specular",
    swatch: "linear-gradient(135deg, #0b1a3d 0%, #38bdf8 55%, #818cf8 100%)",
    dot: "#7dd3fc",
  },
  {
    id: "aurora-mesh",
    cat: "glass",
    tone: "dark",
    name: "Aurora & Mesh",
    shortName: "Aurora",
    desc: "Dải cực quang chuyển động mượt trên nền mesh đa sắc",
    swatch: "linear-gradient(135deg, #064e3b 0%, #4f46e5 55%, #db2777 100%)",
    dot: "#34d399",
  },
  {
    id: "rose-quartz",
    cat: "glass",
    tone: "dark",
    name: "Rosé Quartz",
    shortName: "Rosé Quartz",
    desc: "Kính mờ thạch anh hồng dịu mắt, ánh hoàng hôn mềm mại",
    swatch: "linear-gradient(135deg, #24101d 0%, #f472b6 58%, #fda4af 100%)",
    dot: "#f472b6",
  },
  {
    id: "y2k-hologram",
    cat: "glass",
    tone: "dark",
    name: "Iridescent Holo",
    shortName: "Holo Glass",
    desc: "Kính cầu vồng Y2K chuyển sắc cyan, tím lavender & hồng",
    swatch: "linear-gradient(135deg, #0b0d24 0%, #67e8f9 50%, #e879f9 100%)",
    dot: "#67e8f9",
  },
  {
    id: "clay-soft3d",
    cat: "3d",
    tone: "light",
    name: "Claymorphism 3D",
    shortName: "Clay 3D",
    desc: "Đất sét nổi khối 3D mềm mại, sáng dịu & bóng 2 tầng",
    swatch: "linear-gradient(135deg, #e5eaf4 0%, #c7d2fe 55%, #bbf7d0 100%)",
    dot: "#4f46e5",
  },
  {
    id: "dark-clay",
    cat: "3d",
    tone: "dark",
    name: "Dark Clay 3D",
    shortName: "Dark Clay",
    desc: "Đất sét 3D tông xám chàm ban đêm, nổi khối mịn không chói",
    swatch: "linear-gradient(135deg, #1a1d26 0%, #312e81 60%, #818cf8 100%)",
    dot: "#818cf8",
  },
  {
    id: "brutalist-mono",
    cat: "3d",
    tone: "light",
    name: "Swiss Editorial",
    shortName: "Swiss Mono",
    desc: "Tạp chí in tối giản nét mảnh sắc sảo, tương phản rõ ràng",
    swatch: "linear-gradient(135deg, #ffffff 0%, #e4e4e7 75%, #18181b 100%)",
    dot: "#111111",
  },
  {
    id: "velvet-sunset",
    cat: "dark",
    tone: "dark",
    name: "Velvet Sunset",
    shortName: "Velvet",
    desc: "Không gian đĩa than ấm áp, rượu vang & hổ phách",
    swatch: "linear-gradient(135deg, #270e18 0%, #9d174d 55%, #f59e0b 100%)",
    dot: "#f59e0b",
  },
  {
    id: "cyber-neon",
    cat: "dark",
    tone: "dark",
    name: "Neon Synthwave",
    shortName: "Synthwave",
    desc: "Tối sâu tương phản cao, viền sáng cyan & magenta",
    swatch: "linear-gradient(135deg, #060417 0%, #0891b2 55%, #d946ef 100%)",
    dot: "#22d3ee",
  },
  {
    id: "golden-luxury",
    cat: "dark",
    tone: "dark",
    name: "Black & Gold",
    shortName: "Gold Noir",
    desc: "Hi-Fi sang trọng với sắc đen tuyền & điểm nhấn vàng kim",
    swatch: "linear-gradient(135deg, #090806 0%, #422006 55%, #eab308 100%)",
    dot: "#eab308",
  },
  {
    id: "amoled-pitch",
    cat: "dark",
    tone: "dark",
    name: "AMOLED Pitch",
    shortName: "AMOLED",
    desc: "Đen tuyệt đối #000000 tối ưu màn hình OLED & tiết kiệm pin",
    swatch: "linear-gradient(135deg, #000000 0%, #0b1f12 75%, #1db954 100%)",
    dot: "#1db954",
  },
  {
    id: "spotify-emerald",
    cat: "dark",
    tone: "dark",
    name: "Emerald Lounge",
    shortName: "Emerald",
    desc: "Xanh ngọc lục bảo êm dịu, cảm giác phòng nghe acoustic",
    swatch: "linear-gradient(135deg, #040f0a 0%, #065f46 55%, #10b981 100%)",
    dot: "#10b981",
  },
  {
    id: "crimson-noir",
    cat: "dark",
    tone: "dark",
    name: "Crimson Noir",
    shortName: "Crimson",
    desc: "Đỏ ruby trầm lắng trên nền than tối đầy chiều sâu",
    swatch: "linear-gradient(135deg, #0c0608 0%, #881337 55%, #f43f5e 100%)",
    dot: "#f43f5e",
  },
  {
    id: "tokyo-night",
    cat: "dark",
    tone: "dark",
    name: "Tokyo Night",
    shortName: "Tokyo Night",
    desc: "Đêm mưa Tokyo xanh tím dịu nhẹ, đọc lâu không mỏi mắt",
    swatch: "linear-gradient(135deg, #16161e 0%, #24283b 55%, #7aa2f7 100%)",
    dot: "#7aa2f7",
  },
  {
    id: "catppuccin-mocha",
    cat: "dark",
    tone: "dark",
    name: "Catppuccin Mocha",
    shortName: "Mocha",
    desc: "Bảng màu pastel cà phê ấm áp & dịu mắt kinh điển",
    swatch: "linear-gradient(135deg, #1e1e2e 0%, #313244 55%, #cba6f7 100%)",
    dot: "#cba6f7",
  },
  {
    id: "nord-polar",
    cat: "dark",
    tone: "dark",
    name: "Nordic Fjord",
    shortName: "Nordic",
    desc: "Xanh băng Bắc Âu thanh tĩnh, cân bằng sắc độ hoàn hảo",
    swatch: "linear-gradient(135deg, #242933 0%, #3b4252 55%, #88c0d0 100%)",
    dot: "#88c0d0",
  },
  {
    id: "dracula-bloom",
    cat: "dark",
    tone: "dark",
    name: "Dracula Bloom",
    shortName: "Dracula",
    desc: "Tím khói cổ điển pha sắc hồng hoa anh đào nhẹ nhàng",
    swatch: "linear-gradient(135deg, #1e1f29 0%, #44475a 55%, #ff79c6 100%)",
    dot: "#ff79c6",
  },
  {
    id: "frost-light",
    cat: "glass",
    tone: "light",
    name: "Frost Daylight",
    shortName: "Frost Light",
    desc: "Kính mờ bạch kim sáng dịu tinh khiết cho ban ngày",
    swatch: "linear-gradient(135deg, #f8fafc 0%, #e0f2fe 55%, #ede9fe 100%)",
    dot: "#0f172a",
  },
  {
    id: "sakura-cloud",
    cat: "light",
    tone: "light",
    name: "Sakura Mist",
    shortName: "Sakura",
    desc: "Sương mai hoa anh đào Nhật Bản nhẹ nhàng, thanh thoát",
    swatch: "linear-gradient(135deg, #fdf2f6 0%, #fbcfe8 55%, #fed7aa 100%)",
    dot: "#db2777",
  },
  {
    id: "matcha-sage",
    cat: "light",
    tone: "light",
    name: "Matcha Zen",
    shortName: "Matcha",
    desc: "Trà xanh matcha dịu nhẹ giúp tập trung & thư giãn",
    swatch: "linear-gradient(135deg, #eff4eb 0%, #d9f99d 55%, #a7f3d0 100%)",
    dot: "#4d7c0f",
  },
  {
    id: "solar-cream",
    cat: "light",
    tone: "light",
    name: "Cream Editorial",
    shortName: "Cream",
    desc: "Giấy ngà ấm áp như trang sách nhạc, chống chói ban ngày",
    swatch: "linear-gradient(135deg, #f7f1e3 0%, #fde68a 55%, #fdba74 100%)",
    dot: "#c2410c",
  },
];

function hexToRgbTuple(hex) {
  const clean = String(hex || "").replace("#", "");
  if (clean.length !== 6) return "56, 189, 248";
  const r = parseInt(clean.slice(0, 2), 16) || 56;
  const g = parseInt(clean.slice(2, 4), 16) || 189;
  const b = parseInt(clean.slice(4, 6), 16) || 248;
  return `${r}, ${g}, ${b}`;
}

function rgbToHex(r, g, b) {
  const clamp = (v) => Math.max(0, Math.min(255, Math.round(v)));
  return `#${[clamp(r), clamp(g), clamp(b)].map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}

function applyWallpaperVars() {
  const rootStyle = document.documentElement.style;
  const c = appState.themeCustom || {};
  const blur = Number.isFinite(Number(c.blur)) ? Math.max(0, Math.min(24, Number(c.blur))) : 6;
  const dim = Number.isFinite(Number(c.dim)) ? Math.max(20, Math.min(90, Number(c.dim))) : 58;
  rootStyle.setProperty("--wp-blur", `${blur}px`);
  rootStyle.setProperty("--wp-dim", (dim / 100).toFixed(2));
  rootStyle.setProperty("--anime-tint", c.bgTint || "#0b1120");
  rootStyle.setProperty("--anime-accent", c.accent || "#38bdf8");
  rootStyle.setProperty("--anime-accent2", c.accent2 || "#a78bfa");
  rootStyle.setProperty("--anime-glow", c.glow || hexToRgbTuple(c.accent || "#38bdf8"));
}

async function extractImagePalette(imgUrl) {
  return new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => {
      try {
        const w = 48;
        const h = 48;
        const canvas = document.createElement("canvas");
        canvas.width = w;
        canvas.height = h;
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        ctx.drawImage(img, 0, 0, w, h);
        const data = ctx.getImageData(0, 0, w, h).data;
        let rSum = 0, gSum = 0, bSum = 0, cnt = 0;
        let bestAccent = [56, 189, 248], bestScore = -1;
        let bestAccent2 = [167, 139, 250], bestScore2 = -1;

        for (let i = 0; i < data.length; i += 4) {
          const r = data[i], g = data[i + 1], b = data[i + 2];
          rSum += r; gSum += g; bSum += b; cnt++;
          const mx = Math.max(r, g, b), mn = Math.min(r, g, b);
          const sat = mx > 0 ? (mx - mn) / mx : 0;
          const lum = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
          // Prefer vivid, readable mid-bright highlights for UI accents
          if (lum > 0.24 && lum < 0.88) {
            const score = sat * 2.2 + (1 - Math.abs(lum - 0.62));
            if (score > bestScore) {
              bestScore = score;
              bestAccent = [r, g, b];
            } else if (score > bestScore2) {
              const dist = Math.abs(r - bestAccent[0]) + Math.abs(g - bestAccent[1]) + Math.abs(b - bestAccent[2]);
              if (dist > 85) {
                bestScore2 = score;
                bestAccent2 = [r, g, b];
              }
            }
          }
        }
        const avgR = cnt ? rSum / cnt : 16;
        const avgG = cnt ? gSum / cnt : 20;
        const avgB = cnt ? bSum / cnt : 34;
        // Deepen average color into a soft readable dark scrim tint
        const bgTint = rgbToHex(avgR * 0.22 + 8, avgG * 0.22 + 8, avgB * 0.24 + 12);
        const lift = (rgb) => rgb.map((v) => Math.min(245, Math.round(v * 0.85 + 38)));
        const a1 = lift(bestAccent);
        const a2 = bestScore2 > 0 ? lift(bestAccent2) : [Math.min(245, a1[0] + 24), Math.min(245, a1[1] + 18), Math.min(245, a1[2] + 30)];
        resolve({
          bgTint,
          accent: rgbToHex(a1[0], a1[1], a1[2]),
          accent2: rgbToHex(a2[0], a2[1], a2[2]),
          glow: `${a1[0]}, ${a1[1]}, ${a1[2]}`,
        });
      } catch {
        resolve(null);
      }
    };
    img.onerror = () => resolve(null);
    img.src = imgUrl;
  });
}

async function loadAnimeThemesManifest(force = false) {
  if (appState.animeThemesData && !force) return appState.animeThemesData;
  if (appState.animeThemesLoading) return null;
  appState.animeThemesLoading = true;
  try {
    const data = await api("/api/themes/anime");
    appState.animeThemesData = data || { collections: [], items: [] };
    if (appState.theme.startsWith("anime:") && appState.theme !== "anime:custom") {
      const fid = appState.theme.slice(6);
      const hit = (appState.animeThemesData.items || []).find((x) => x.id === fid);
      if (hit) {
        const lbl = $("#theme-quick-label");
        if (lbl) lbl.textContent = hit.name.slice(0, 14);
      }
    }
    return appState.animeThemesData;
  } catch {
    return null;
  } finally {
    appState.animeThemesLoading = false;
  }
}

function getFilteredAnimeItems() {
  const items = appState.animeThemesData?.items || [];
  const col = appState.animeFolderFilter;
  const q = (appState.animeSearchQuery || "").trim().toLowerCase();
  return items.filter((item) => {
    if (col && col !== "all" && item.colId !== col) return false;
    if (q && !item.name.toLowerCase().includes(q) && !item.colName.toLowerCase().includes(q)) return false;
    return true;
  });
}

function applyTheme(themeId, persist = true, extraPalette = null) {
  const raw = String(themeId || "obsidian");
  const wpImg = $("#theme-wallpaper-img");
  const lbl = $("#theme-quick-label");

  if (raw.startsWith("anime:")) {
    appState.theme = raw;
    document.documentElement.removeAttribute("data-theme");
    document.documentElement.setAttribute("data-tone", "dark");
    document.documentElement.setAttribute("data-has-wallpaper", "1");

    let wpUrl = "";
    let shortText = "Anime";
    if (raw === "anime:custom") {
      const p = appState.themeCustom?.customPath || "";
      wpUrl = p ? `/api/themes/custom-wallpaper?path=${encodeURIComponent(p)}&t=${Date.now()}` : "";
      shortText = "Custom";
    } else {
      const fileId = raw.slice(6);
      wpUrl = `/api/themes/wallpaper/${encodeURIComponent(fileId)}?sz=1600`;
      const hit = (appState.animeThemesData?.items || []).find((x) => x.id === fileId);
      if (hit) {
        shortText = hit.name.slice(0, 14);
        appState.themeCustom = {
          ...appState.themeCustom,
          accent: hit.accent,
          accent2: hit.accent2,
          bgTint: hit.bgTint,
          glow: hit.glow || hexToRgbTuple(hit.accent),
        };
      }
    }
    if (extraPalette) {
      appState.themeCustom = { ...appState.themeCustom, ...extraPalette };
    }
    if (wpImg) wpImg.style.backgroundImage = wpUrl ? `url("${wpUrl}")` : "none";
    applyWallpaperVars();
    if (lbl) lbl.textContent = shortText;
  } else {
    const found = THEMES.find((t) => t.id === raw) || THEMES[0];
    appState.theme = found.id;
    document.documentElement.removeAttribute("data-has-wallpaper");
    document.documentElement.setAttribute("data-tone", found.tone || "dark");
    if (wpImg) wpImg.style.backgroundImage = "none";
    const rootStyle = document.documentElement.style;
    rootStyle.removeProperty("--anime-tint");
    rootStyle.removeProperty("--anime-accent");
    rootStyle.removeProperty("--anime-accent2");
    rootStyle.removeProperty("--anime-glow");

    if (found.id === "obsidian") {
      document.documentElement.removeAttribute("data-theme");
    } else {
      document.documentElement.setAttribute("data-theme", found.id);
    }
    if (lbl) lbl.textContent = found.shortName;
  }

  renderThemePopover();
  if (appState.view === "settings") {
    $$(".theme-card[data-theme-id]").forEach((el) => {
      el.classList.toggle("active", el.dataset.themeId === appState.theme);
    });
  }
  if (persist) scheduleSaveState();
}

async function pickRandomTheme(preferAnime = false) {
  if (preferAnime || appState.themeCategory === "anime") {
    const data = await loadAnimeThemesManifest();
    const pool = getFilteredAnimeItems();
    const list = pool.length ? pool : (data?.items || []);
    if (!list.length) {
      toast("Không tải được danh sách Anime/Japanese");
      return;
    }
    const chosen = list[Math.floor(Math.random() * list.length)];
    applyTheme(`anime:${chosen.id}`, true, {
      accent: chosen.accent,
      accent2: chosen.accent2,
      bgTint: chosen.bgTint,
      glow: chosen.glow,
    });
    toast(`Anime: ${chosen.name} (${chosen.colName})`);
    return;
  }
  const corePool = getThemesForCategory(appState.themeCategory);
  const candidates = corePool.filter((t) => t.id !== appState.theme);
  const pickList = candidates.length ? candidates : corePool;
  const chosen = pickList[Math.floor(Math.random() * pickList.length)];
  if (chosen) {
    applyTheme(chosen.id, true);
    toast(`Giao diện: ${chosen.name}`);
  }
}

function getThemesForCategory(cat) {
  if (!cat || cat === "all") return THEMES;
  if (cat === "light") return THEMES.filter((t) => t.cat === "light" || t.tone === "light");
  return THEMES.filter((t) => t.cat === cat);
}

function renderThemePopover() {
  const pop = $("#theme-popover");
  if (!pop) return;
  const animeTotal = appState.animeThemesData?.items?.length || 805;
  const isAnimeActive = appState.theme.startsWith("anime:");
  pop.innerHTML = `
    <div class="theme-pop-header">
      <span>Themes (${THEMES.length} + ${animeTotal} Anime)</span>
      <div style="display:flex;gap:4px">
        <button class="chip-btn" id="pop-btn-random-anime" style="padding:2px 8px;font-size:11px">Random</button>
        <button class="chip-btn" id="pop-btn-open-studio" style="padding:2px 8px;font-size:11px">Studio</button>
      </div>
    </div>
    ${isAnimeActive ? `
      <button class="theme-pop-item active" data-theme-id="${esc(appState.theme)}">
        <span class="theme-swatch" style="background:linear-gradient(135deg, ${appState.themeCustom?.bgTint || "#0b1120"} 0%, ${appState.themeCustom?.accent || "#38bdf8"} 100%)"></span>
        <span class="theme-pop-meta">
          <div class="theme-pop-name">Đang dùng Anime Theme</div>
          <div class="theme-pop-sub">${esc(appState.theme === "anime:custom" ? "Ảnh tùy chọn từ máy" : "Màu tự động theo artwork")}</div>
        </span>
      </button>
    ` : ""}
    ${THEMES.map((t) => `
      <button class="theme-pop-item ${appState.theme === t.id ? "active" : ""}" data-theme-id="${t.id}">
        <span class="theme-swatch" style="background:${t.swatch}"></span>
        <span class="theme-pop-meta">
          <div class="theme-pop-name">${esc(t.name)}</div>
          <div class="theme-pop-sub">${esc(t.desc)}</div>
        </span>
      </button>
    `).join("")}
  `;
  pop.querySelector("#pop-btn-random-anime")?.addEventListener("click", async (e) => {
    e.stopPropagation();
    pop.style.display = "none";
    await pickRandomTheme(true);
  });
  pop.querySelector("#pop-btn-open-studio")?.addEventListener("click", (e) => {
    e.stopPropagation();
    pop.style.display = "none";
    navigate("settings");
  });
  pop.querySelectorAll(".theme-pop-item").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      applyTheme(btn.dataset.themeId, true);
      pop.style.display = "none";
      const found = THEMES.find((x) => x.id === btn.dataset.themeId);
      if (found) toast(`Giao diện: ${found.name}`);
    });
  });
}

let saveStateTimer = null;
function scheduleSaveState() {
  clearTimeout(saveStateTimer);
  saveStateTimer = setTimeout(() => {
    fetch("/api/state", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        queue: appState.queue,
        currentIndex: appState.currentIndex,
        volume: appState.volume,
        muted: appState.muted,
        shuffle: appState.shuffle,
        repeat: appState.repeat,
        endlessPlayback: appState.endlessPlayback,
        prefetchCount: appState.prefetchCount,
        theme: appState.theme,
        themeCustom: appState.themeCustom,
        audioDsp: appState.audioDsp,
        desktop: appState.desktop,
        lyricsBilingual: appState.lyricsBilingual,
        tasteGenres: appState.tasteGenres,
        tasteExplore: appState.tasteExplore,
        profileAvatar: appState.profileAvatar || "",
        recentTracks: appState.recentTracks.slice(0, 50),
      }),
    }).catch(() => {});
  }, 450);
}

/* ==========================================================================
   DUAL-DECK GAPLESS AUDIO ENGINE (Zero-Delay Auto-Advance)
   ========================================================================== */
class DualDeckEngine {
  constructor() {
    this.decks = [$("#deck-a"), $("#deck-b")];
    this.dsp = new window.SoraAudioDSP(this.decks);
    this.activeIdx = 0;
    this.standbyTrackId = null;
    this.isPlayingIntent = false;
    this.isLoading = false;
    this.playToken = 0;
    this.retryCount = 0;
    this.usedRefreshRetry = false;
    this.consecutiveErrors = 0;
    this.handledErrorKey = "";
    this.lastTimeCheck = 0;
    this.stallTicks = 0;
    this.loadStartedAt = 0;
    this.advancingForToken = -1;
    this.crossfadeInFlightForToken = -1;

    this.decks.forEach((d, idx) => {
      d.addEventListener("ended", () => {
        if (idx === this.activeIdx) this.onTrackFinished("ended_event");
      });
      d.addEventListener("playing", () => {
        if (idx !== this.activeIdx) return;
        this.isLoading = false;
        this.retryCount = 0;
        this.usedRefreshRetry = false;
        this.consecutiveErrors = 0;
        this.handledErrorKey = "";
        this.stallTicks = 0;
        updateTransportUI();
      });
      d.addEventListener("waiting", () => {
        if (idx !== this.activeIdx) return;
        this.isLoading = true;
        updateTransportUI();
      });
      d.addEventListener("canplay", () => {
        if (idx !== this.activeIdx) return;
        this.isLoading = false;
        updateTransportUI();
      });
      d.addEventListener("pause", () => {
        if (idx !== this.activeIdx) return;
        // Guard: Chromium WebM streams sometimes pause at duration - 0.1s without firing `ended`
        if (this.isPlayingIntent && d.duration > 3 && d.currentTime >= d.duration - 0.35) {
          this.onTrackFinished("pause_at_eof");
          return;
        }
        updateTransportUI();
      });
      d.addEventListener("timeupdate", () => {
        if (idx !== this.activeIdx) return;
        onPlaybackTick(d.currentTime, d.duration);
      });
      d.addEventListener("progress", () => {
        if (idx !== this.activeIdx) return;
        updateBufferBar(d);
      });
      d.addEventListener("error", () => {
        if (idx !== this.activeIdx) return;
        this.handleStreamError();
      });
    });

    // High-precision Watchdog (150ms): guarantees auto-next NEVER hangs & recovers stalls
    setInterval(() => this.watchdogTick(), 150);
  }

  get active() { return this.decks[this.activeIdx]; }
  get standby() { return this.decks[1 - this.activeIdx]; }

  applyVolume() {
    this.dsp.setMasterVolume(appState.volume, appState.muted);
  }

  applyDspConfig(patch = {}) {
    appState.audioDsp = { ...appState.audioDsp, ...patch };
    this.dsp.applyConfig(appState.audioDsp);
    window.__updateDspIndicator?.();
  }

  getNextIndex(manual = false) {
    const len = appState.queue.length;
    if (len === 0) return -1;
    if (!manual && appState.repeat === "one") return appState.currentIndex;
    if (appState.shuffle && len > 1) {
      let cand = appState.currentIndex;
      for (let i = 0; i < 6 && cand === appState.currentIndex; i++) {
        cand = Math.floor(Math.random() * len);
      }
      return cand;
    }
    if (appState.currentIndex + 1 < len) return appState.currentIndex + 1;
    if (appState.repeat === "all") return 0;
    return -1;
  }

  async loadAndPlay(index, { autoplay = true, refresh = false, crossfadeSec = 0 } = {}) {
    if (index < 0 || index >= appState.queue.length) return;
    window.__flushListeningStats?.(false);
    const track = appState.queue[index];
    appState.currentIndex = index;
    this.playToken++;
    const myToken = this.playToken;
    this.retryCount = 0;
    this.usedRefreshRetry = false;
    this.handledErrorKey = "";
    this.lastTimeCheck = 0;
    this.stallTicks = 0;
    this.loadStartedAt = performance.now();
    this.advancingForToken = -1;
    this.crossfadeInFlightForToken = -1;
    this.isPlayingIntent = autoplay;

    if (autoplay) {
      this.dsp.ensureInit();
      this.dsp.resetSleepFade();
      this.dsp.applyConfig(appState.audioDsp);
    }

    // Check if Standby Deck ALREADY preloaded this exact track! -> INSTANT (<20ms) SWAP or SMOOTH CROSSFADE!
    const canInstantSwap =
      !refresh &&
      this.standbyTrackId === track.id &&
      this.standby.src &&
      this.standby.readyState >= 2;

    if (canInstantSwap) {
      const oldIdx = this.activeIdx;
      const newIdx = 1 - this.activeIdx;
      const oldDeck = this.decks[oldIdx];
      const newDeck = this.decks[newIdx];
      const doXfade = autoplay && crossfadeSec > 0.4 && !oldDeck.paused;

      this.activeIdx = newIdx;
      this.standbyTrackId = null;
      newDeck.currentTime = 0;
      this.isLoading = false;

      if (doXfade) {
        this.dsp.startCrossfade(oldIdx, newIdx, crossfadeSec, () => {
          try {
            oldDeck.pause();
            oldDeck.currentTime = 0;
          } catch {}
        });
      } else {
        this.dsp.setActiveDeckImmediate(newIdx);
        oldDeck.pause();
        oldDeck.currentTime = 0;
      }

      this.applyVolume();
      this.dsp.applyConfig(appState.audioDsp);
      onTrackChanged(track);
      window.__jamOnLocalTrackChange?.(track, autoplay);
      if (autoplay) {
        try {
          await newDeck.play();
        } catch {
          this.isPlayingIntent = false;
        }
      }
      updateTransportUI();
      this.triggerUpcomingPrefetch();
      scheduleSaveState();
      return;
    }

    // Standard fast load on active deck
    this.dsp.setActiveDeckImmediate(this.activeIdx);
    this.standby.pause();
    this.isLoading = autoplay;
    onTrackChanged(track);
    window.__jamOnLocalTrackChange?.(track, autoplay);
    updateTransportUI();

    const deck = this.active;
    deck.pause();
    deck.src = streamUrlFor(track, refresh);
    this.applyVolume();
    this.dsp.applyConfig(appState.audioDsp);
    deck.load();

    if (autoplay) {
      try {
        await deck.play();
        if (this.playToken === myToken) {
          this.isLoading = false;
          updateTransportUI();
        }
      } catch (err) {
        if (this.playToken === myToken && err?.name !== "AbortError") {
          this.isLoading = false;
          if (err?.name === "NotAllowedError") {
            this.isPlayingIntent = false;
            updateTransportUI();
          } else {
            updateTransportUI();
            this.handleStreamError();
          }
        }
      }
    }

    this.triggerUpcomingPrefetch();
    scheduleSaveState();
  }

  togglePlay() {
    const track = appState.queue[appState.currentIndex];
    if (!track) return;
    const deck = this.active;
    if (!deck.src || deck.error || deck.readyState === 0) {
      this.consecutiveErrors = 0;
      this.loadAndPlay(appState.currentIndex, { autoplay: true });
      return;
    }
    if (deck.paused) {
      this.consecutiveErrors = 0;
      this.dsp.ensureInit();
      this.dsp.resetSleepFade();
      this.dsp.applyConfig(appState.audioDsp);
      this.isPlayingIntent = true;
      deck.play().catch((err) => {
        if (err?.name !== "AbortError") {
          this.loadAndPlay(appState.currentIndex, { autoplay: true, refresh: false });
        }
      });
      window.__jamOnLocalPlayback?.("play", (deck.currentTime || 0) * 1000);
    } else {
      this.isPlayingIntent = false;
      this.dsp.cancelCrossfade?.(this.activeIdx);
      deck.pause();
      if (this.standby && !this.standby.paused) this.standby.pause();
      window.__flushListeningStats?.(false);
      window.__jamOnLocalPlayback?.("pause", (deck.currentTime || 0) * 1000);
    }
    updateTransportUI();
  }

  seekTo(seconds) {
    const deck = this.active;
    if (!deck.src || !isFinite(deck.duration) || deck.duration <= 0) return;
    const targetSec = Math.max(0, Math.min(deck.duration - 0.05, seconds));
    deck.currentTime = targetSec;
    onPlaybackTick(deck.currentTime, deck.duration);
    window.__jamOnLocalPlayback?.("seek", targetSec * 1000);
  }

  async next(manual = true) {
    if (manual && window.__jamTryNext?.()) return;
    if (manual) this.consecutiveErrors = 0;
    const nextIdx = this.getNextIndex(manual);
    if (nextIdx !== -1) {
      await this.loadAndPlay(nextIdx, { autoplay: true });
      return;
    }
    // At end of queue: try Endless Radio before stopping!
    if (appState.endlessPlayback && appState.queue.length > 0) {
      const added = await ensureEndlessRadio(true);
      if (added > 0 && appState.currentIndex + 1 < appState.queue.length) {
        await this.loadAndPlay(appState.currentIndex + 1, { autoplay: true });
        return;
      }
    }
    this.isPlayingIntent = false;
    updateTransportUI();
    toast("Đã phát hết hàng đợi");
  }

  async prev() {
    this.consecutiveErrors = 0;
    if (this.active.currentTime > 3.5) {
      this.seekTo(0);
      return;
    }
    if (appState.currentIndex > 0) {
      await this.loadAndPlay(appState.currentIndex - 1, { autoplay: true });
    } else if (appState.repeat === "all" && appState.queue.length > 0) {
      await this.loadAndPlay(appState.queue.length - 1, { autoplay: true });
    } else {
      this.seekTo(0);
    }
  }

  onTrackFinished(reason) {
    if (this.advancingForToken === this.playToken) return;
    this.advancingForToken = this.playToken;
    window.__flushListeningStats?.(true);
    if (window.__consumeSleepEndOfTrack?.()) {
      this.isPlayingIntent = false;
      this.active.pause();
      updateTransportUI();
      return;
    }
    this.next(false);
  }

  watchdogTick() {
    const d = this.active;
    if (!this.isPlayingIntent || !d.src) return;

    // 0. Smooth Crossfade trigger (when crossfadeSec > 0 and standby deck is ready)
    const xfade = Number(appState.audioDsp?.crossfadeSec || 0);
    if (
      xfade >= 1 &&
      !d.paused &&
      isFinite(d.duration) &&
      d.duration > xfade + 5 &&
      this.crossfadeInFlightForToken !== this.playToken &&
      !window.__isSleepEndOfTrackArmed?.()
    ) {
      const rem = d.duration - d.currentTime;
      if (rem <= xfade && rem > 0.35) {
        const nextIdx = this.getNextIndex(false);
        const nxt = nextIdx !== -1 ? appState.queue[nextIdx] : null;
        if (nxt && this.standbyTrackId === nxt.id && this.standby.readyState >= 2) {
          this.crossfadeInFlightForToken = this.playToken;
          this.advancingForToken = this.playToken;
          window.__flushListeningStats?.(true);
          this.loadAndPlay(nextIdx, { autoplay: true, crossfadeSec: Math.min(xfade, Math.max(0.8, rem - 0.1)) });
          return;
        }
      }
    }

    // 1. End-of-track precision guard (catches WebM/Opus streams that hang at EOF!)
    if (isFinite(d.duration) && d.duration > 3 && d.currentTime >= d.duration - 0.18) {
      this.onTrackFinished("watchdog_eof");
      return;
    }

    // 2. Stall recovery guard:
    //    - Initial cold resolve (especially uncached / HLS fallback) can take 8-16s; allow up to 25s before aborting!
    //    - Mid-playback stall (audio already started / readyState >= 2) recovers after ~10s.
    if (!d.paused) {
      if (Math.abs(d.currentTime - this.lastTimeCheck) < 0.01) {
        const isInitialLoad = (this.isLoading || d.readyState < 2) && d.currentTime < 0.05;
        if (isInitialLoad) {
          this.stallTicks = 0;
          if (this.loadStartedAt > 0 && performance.now() - this.loadStartedAt >= 25000) {
            this.loadStartedAt = performance.now();
            this.handleStreamError();
          }
        } else {
          this.stallTicks++;
          if (this.stallTicks >= 67) { // ~10s stalled mid-track
            this.stallTicks = 0;
            this.handleStreamError();
          }
        }
      } else {
        this.stallTicks = 0;
        this.lastTimeCheck = d.currentTime;
        this.loadStartedAt = performance.now();
      }
    }
  }

  async handleStreamError() {
    if (!this.isPlayingIntent) return;
    const errKey = `${this.playToken}:${this.retryCount}`;
    if (this.handledErrorKey === errKey) return;
    this.handledErrorKey = errKey;

    const track = appState.queue[appState.currentIndex];
    if (!track) return;

    if (appState.desktop?.offlineMode && track.source !== "local" && appState.prefetchStatuses[track.id] !== "ready") {
      toast(`Offline: Bỏ qua "${track.title}" (chưa cache)`);
      this.onTrackFinished("offline_skip");
      return;
    }

    const isCached = appState.prefetchStatuses[track.id] === "ready";
    const pos = this.active.currentTime || 0;
    const allowRetry =
      track.source !== "local" &&
      (this.retryCount === 0 || (this.retryCount === 1 && (!this.usedRefreshRetry || pos > 1)));
    if (allowRetry) {
      const useRefresh = !isCached || this.retryCount >= 1 || pos > 1;
      this.retryCount++;
      this.usedRefreshRetry = useRefresh;
      this.stallTicks = 0;
      this.lastTimeCheck = pos;
      this.loadStartedAt = performance.now();
      this.isLoading = true;
      updateTransportUI();
      toast(
        useRefresh ? `Đang làm mới luồng phát: ${track.title}...` : `Đang thử phát lại từ cache: ${track.title}...`,
        2200,
      );
      const retryTok = this.playToken;
      this.active.src = streamUrlFor(track, useRefresh);
      this.active.load();
      if (pos > 1) {
        this.active.addEventListener("loadedmetadata", () => {
          if (this.playToken !== retryTok) return;
          try { this.active.currentTime = pos; } catch {}
        }, { once: true });
      }
      this.active.play().catch((err) => {
        if (err?.name !== "AbortError") {
          this.isLoading = false;
          updateTransportUI();
        }
      });
      return;
    }

    if (window.__jamOnTrackLoadFailed?.(track)) {
      this.isPlayingIntent = false;
      this.isLoading = false;
      updateTransportUI();
      return;
    }

    this.consecutiveErrors++;
    if (this.consecutiveErrors >= 5) {
      this.isPlayingIntent = false;
      this.isLoading = false;
      this.active.pause();
      updateTransportUI();
      toast("Tạm dừng phát do nhiều bài liên tiếp lỗi luồng — bấm Phát để thử lại");
      return;
    }

    toast(`Không phát được "${track.title}" — tự chuyển bài tiếp theo`);
    this.onTrackFinished("error_skip");
  }

  triggerUpcomingPrefetch() {
    // Ensure Endless Radio keeps queue stocked when <= 2 tracks remain
    if (appState.endlessPlayback && appState.queue.length - 1 - appState.currentIndex <= 2) {
      ensureEndlessRadio(false);
    }

    const upcoming = [];
    const n = Math.max(1, Math.min(3, appState.prefetchCount || 2));
    for (let offset = 1; offset <= n; offset++) {
      const idx = appState.currentIndex + offset;
      if (idx < appState.queue.length) upcoming.push(appState.queue[idx]);
    }
    if (!upcoming.length) {
      updatePrefetchPill("idle", "End of queue");
      return;
    }

    const ids = upcoming.map((t) => t.id);
    fetch("/api/prefetch", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ ids }),
    })
      .then((r) => r.json())
      .then((data) => {
        Object.assign(appState.prefetchStatuses, data.statuses || {});
        this.preloadStandbyIfReady(upcoming[0]);
        renderQueueIfOpen();
        updateNowPlayingNextChip();
      })
      .catch(() => {});

    // Background-resolve lyrics for next 2 tracks so Now Playing lyrics appear in ~0ms
    const lyricsTodo = upcoming
      .slice(0, 2)
      .filter((t) => t && t.id && !_lyricsPrefetchedIds.has(t.id));
    if (lyricsTodo.length) {
      lyricsTodo.forEach((t) => _lyricsPrefetchedIds.add(t.id));
      fetch("/api/lyrics/prefetch", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          tracks: lyricsTodo.map((t) => ({
            id: t.id || "",
            title: t.title || "",
            artist: t.artist || "",
            duration: Number(t.duration || 0),
          })),
        }),
      }).catch(() => {});
    }
  }

  preloadStandbyIfReady(nextTrack) {
    if (!nextTrack) return;
    const st = appState.prefetchStatuses[nextTrack.id];
    if (st === "ready" || nextTrack.source === "local") {
      if (this.standbyTrackId !== nextTrack.id) {
        this.standbyTrackId = nextTrack.id;
        this.standby.pause();
        this.standby.preload = "auto";
        this.standby.src = streamUrlFor(nextTrack, false);
        this.standby.load();
      }
      updatePrefetchPill("ready", "Next Ready • 0ms");
    } else {
      updatePrefetchPill("caching", "Prefetching next...");
    }
  }
}

const player = new DualDeckEngine();
window.player = player;
window.appState = appState;

// Poll prefetch statuses smoothly every 1.8s so standby deck preloads as soon as cache finishes
let prefetchPollInFlight = false;
setInterval(() => {
  if (prefetchPollInFlight) return;
  const nextIdx = player.getNextIndex(false);
  if (nextIdx === -1 || nextIdx === appState.currentIndex) return;
  const ids = [];
  for (let o = 1; o <= 3; o++) {
    const i = appState.currentIndex + o;
    if (i < appState.queue.length) ids.push(appState.queue[i].id);
  }
  if (!ids.length) return;
  prefetchPollInFlight = true;
  fetch(`/api/prefetch/status?ids=${encodeURIComponent(ids.join(","))}`)
    .then((r) => r.json())
    .then((data) => {
      Object.assign(appState.prefetchStatuses, data.statuses || {});
      if (data.cache) appState.cache = data.cache;
      const nextTrack = appState.queue[nextIdx];
      if (nextTrack) player.preloadStandbyIfReady(nextTrack);
      renderQueueIfOpen();
      updateNowPlayingNextChip();
    })
    .catch(() => {})
    .finally(() => {
      prefetchPollInFlight = false;
    });
}, 1800);

/* ==========================================================================
   ENDLESS PLAYBACK (AUTO-RADIO)
   ========================================================================== */
async function ensureEndlessRadio(forceNotify = false, { replaceUpcoming = false } = {}) {
  if (appState.loadingRadio) return 0;
  const current = appState.queue[appState.currentIndex];
  const candidateSeed = replaceUpcoming
    ? current
    : (current && current.source !== "local" && !String(current.id).startsWith("local::")
        ? current
        : appState.radioSeedTrack);
  const seed = candidateSeed && candidateSeed.source !== "local" && !String(candidateSeed.id).startsWith("local::")
    ? candidateSeed
    : null;
  if (!seed) return 0;
  appState.loadingRadio = true;
  try {
    const keepSlice = replaceUpcoming ? appState.queue.slice(0, appState.currentIndex + 1) : appState.queue;
    const excludeIds = keepSlice
      .slice(-60)
      .map((t) => t?.id)
      .filter((id) => id && !String(id).startsWith("local::"));
    const q = new URLSearchParams({
      mode: "hybrid",
      limit: "18",
      title: seed.title || "",
      artist: seed.artist || "",
      duration: String(Math.round(Number(seed.duration) || 0)),
    });
    if (excludeIds.length) q.set("exclude_ids", excludeIds.join(","));
    const data = await api(`/api/radio/${encodeURIComponent(seed.id)}?${q.toString()}`);
    const existing = new Set(keepSlice.map((t) => t.id));
    const fresh = (data.tracks || []).filter((t) => t && t.id && !existing.has(t.id));
    if (replaceUpcoming) {
      appState.radioSeedTrack = { ...seed };
      if (fresh.length > 0) {
        appState.queue = [...keepSlice, ...fresh];
        scheduleSaveState();
        renderQueueIfOpen();
        if (forceNotify) toast(`Đã gợi ý lại ${fresh.length} bài phù hợp theo "${seed.title}"`);
        player.triggerUpcomingPrefetch();
      } else if (forceNotify) {
        toast("Chưa tìm được gợi ý mới phù hợp hơn");
      }
      return fresh.length;
    }
    if (fresh.length > 0) {
      appState.queue.push(...fresh);
      scheduleSaveState();
      renderQueueIfOpen();
      if (forceNotify) toast(`Đã thêm ${fresh.length} bài gợi ý phù hợp vào hàng đợi`);
      player.triggerUpcomingPrefetch();
    }
    return fresh.length;
  } catch {
    return 0;
  } finally {
    appState.loadingRadio = false;
  }
}

/* ==========================================================================
   AMBIENT COLOR EXTRACTION & MEDIA SESSION (WINDOWS MEDIA KEYS)
   ========================================================================== */
const _ambientColorCache = new Map();
function updateAmbientFromCover(imgUrl) {
  if (!imgUrl) {
    document.documentElement.style.setProperty("--ambient-rgb", "38, 56, 72");
    return;
  }
  const cached = _ambientColorCache.get(imgUrl);
  if (cached) {
    document.documentElement.style.setProperty("--ambient-rgb", cached);
    return;
  }
  const img = new Image();
  img.crossOrigin = "anonymous";
  img.onload = () => {
    try {
      const c = document.createElement("canvas");
      c.width = 16; c.height = 16;
      const ctx = c.getContext("2d");
      ctx.drawImage(img, 0, 0, 16, 16);
      const d = ctx.getImageData(0, 0, 16, 16).data;
      let r = 0, g = 0, b = 0, n = 0;
      for (let i = 0; i < d.length; i += 4) {
        if (d[i] + d[i + 1] + d[i + 2] > 35) {
          r += d[i]; g += d[i + 1]; b += d[i + 2]; n++;
        }
      }
      if (n > 0) {
        const rgbStr = `${Math.round(r / n)}, ${Math.round(g / n)}, ${Math.round(b / n)}`;
        if (_ambientColorCache.size >= 64) {
          const firstKey = _ambientColorCache.keys().next().value;
          if (firstKey !== undefined) _ambientColorCache.delete(firstKey);
        }
        _ambientColorCache.set(imgUrl, rgbStr);
        document.documentElement.style.setProperty("--ambient-rgb", rgbStr);
      }
    } catch {}
  };
  img.src = imgUrl;
}

function updateMediaSession(track) {
  if (!("mediaSession" in navigator) || !track) return;
  const thumb = track.thumbnail || ytFallbackThumb(track) || "";
  navigator.mediaSession.metadata = new MediaMetadata({
    title: track.title,
    artist: track.artist,
    album: track.album || "Sora",
    artwork: thumb ? [
      { src: thumb, sizes: "256x256", type: "image/jpeg" },
      { src: thumb, sizes: "512x512", type: "image/jpeg" },
    ] : [],
  });
  navigator.mediaSession.setActionHandler("play", () => player.togglePlay());
  navigator.mediaSession.setActionHandler("pause", () => player.togglePlay());
  navigator.mediaSession.setActionHandler("previoustrack", () => player.prev());
  navigator.mediaSession.setActionHandler("nexttrack", () => player.next(true));
  navigator.mediaSession.setActionHandler("seekto", (d) => {
    if (d.seekTime != null) {
      player.seekTo(d.seekTime);
      syncMediaPositionState(d.seekTime, player.active.duration || track.duration || 0, true);
    }
  });
  syncMediaPositionState(0, track.duration || 0, true);
}

function syncMediaPositionState(positionSec, durationSec, force = false) {
  if (!("mediaSession" in navigator) || typeof navigator.mediaSession.setPositionState !== "function") return;
  const dur = Number(durationSec);
  if (!isFinite(dur) || dur <= 0) return;
  const now = performance.now();
  if (!force && now - (appState._mediaPosSentAt || 0) < 950) return;
  appState._mediaPosSentAt = now;
  const pos = Math.max(0, Math.min(dur, Number(positionSec) || 0));
  const rate = Math.max(0.5, Math.min(2.0, Number(appState.audioDsp?.speed || 1.0)));
  try {
    navigator.mediaSession.setPositionState({ duration: dur, playbackRate: rate, position: pos });
  } catch {}
}

/* ==========================================================================
   LYRICS & TRACK CHANGE UPDATES
   ========================================================================== */
const _lyricsPrefetchedIds = new Set();
async function fetchLyricsFor(track) {
  if (!track) return;
  if (appState.lyricsTrackId === track.id) return;
  appState.lyricsTrackId = track.id;
  appState.lyricsData = { synced: [], plain: "", source: "", offset: 0, loading: true };
  appState.lyricsSubLines = [];
  appState.activeLyricIdx = -1;
  if (appState.lyricsMode === "search") appState.lyricsMode = "synced";
  if (appState.view === "nowplaying") renderNowPlayingView();
  window.__syncMiniPlayerInfo?.();

  try {
    const q = new URLSearchParams({
      title: track.title || "",
      artist: track.artist || "",
      duration: String(track.duration || 0),
      track_id: track.id || "",
    });
    const data = await api(`/api/lyrics?${q.toString()}`);
    if (appState.lyricsTrackId !== track.id) return;
    appState.lyricsData = {
      synced: data.synced || [],
      plain: data.plain || "",
      source: data.source || "",
      offset: Number(data.offset || 0),
      loading: false,
    };
    if (appState.lyricsBilingual && appState.lyricsBilingual !== "off") {
      window.__loadBilingualLyrics?.(track.id);
    }
    if (appState.view === "nowplaying") renderNowPlayingView();
    window.__syncMiniPlayerInfo?.();
  } catch {
    if (appState.lyricsTrackId === track.id) {
      appState.lyricsData = { synced: [], plain: "", source: "", offset: 0, loading: false };
      if (appState.view === "nowplaying") renderNowPlayingView();
      window.__syncMiniPlayerInfo?.();
    }
  }
}

function adjustLyricsOffset(delta) {
  const tr = appState.queue[appState.currentIndex];
  if (!tr) return;
  const next = delta === 0 ? 0 : Math.max(-5, Math.min(5, Math.round(((appState.lyricsData.offset || 0) + delta) * 10) / 10));
  appState.lyricsData.offset = next;
  const formatted = `${next >= 0 ? "+" : ""}${next.toFixed(1)}s`;
  const el = $("#lyric-offset-val");
  if (el) el.textContent = formatted;
  const inlineEl = $("#np-live-offset-val");
  if (inlineEl) {
    inlineEl.textContent = formatted;
    inlineEl.classList.toggle("active", Math.abs(next) >= 0.05);
  }
  // Recalculate active lyric line immediately
  const lines = appState.lyricsData.synced || [];
  if (lines.length) {
    const cur = player.active.currentTime || 0;
    const adjCur = cur + next;
    let idx = -1;
    for (let i = 0; i < lines.length; i++) {
      if (adjCur >= lines[i].time - 0.15) idx = i;
      else break;
    }
    appState.activeLyricIdx = idx;
    if (appState.view === "nowplaying" && appState.lyricsMode === "synced") {
      const nodes = $$("#np-lyrics-box .lyric-line");
      nodes.forEach((node, i) => {
        node.classList.toggle("active", i === idx);
        node.classList.toggle("past", i < idx);
      });
    }
  }
  clearTimeout(appState._offsetSaveTimer);
  appState._offsetSaveTimer = setTimeout(() => {
    fetch("/api/lyrics/override", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ trackId: tr.id, offset: next }),
    }).catch(() => {});
  }, 220);
}

function onTrackChanged(track) {
  $("#mini-title").textContent = track.title || "Unknown";
  $("#mini-artist").textContent = track.artist || "Unknown";
  const coverWrap = $("#mini-cover-wrap");
  const coverImg = $("#mini-cover");
  if (track.thumbnail || ytFallbackThumb(track)) {
    coverWrap.classList.add("has-img");
    setImgWithFallback(coverImg, track, (loadedUrl) => updateAmbientFromCover(loadedUrl));
  } else {
    coverImg.src = "";
    coverWrap.classList.remove("has-img");
    updateAmbientFromCover("");
  }
  $("#time-current").textContent = "00:00";
  $("#time-total").textContent = fmtTime(track.duration || 0);
  $("#progress-fill").style.width = "0%";
  $("#progress-thumb").style.left = "0%";
  $("#progress-buffer").style.width = "0%";

  updateLikeButton();
  updateMediaSession(track);
  fetchLyricsFor(track);
  window.__onTrackStartedHook?.(track);
  renderQueueIfOpen();
  if (appState.view === "nowplaying") renderNowPlayingView();
  highlightPlayingRows();
}

const _tickDomCache = {
  timeCur: null,
  timeTot: null,
  fill: null,
  thumb: null,
  lyricBox: null,
  lyricNodes: [],
  lyricKey: "",
};

function onPlaybackTick(cur, dur) {
  const track = appState.queue[appState.currentIndex];
  const total = isFinite(dur) && dur > 0 ? dur : (track?.duration || 0);
  if (!_tickDomCache.timeCur?.isConnected) _tickDomCache.timeCur = $("#time-current");
  if (!_tickDomCache.timeTot?.isConnected) _tickDomCache.timeTot = $("#time-total");
  if (!_tickDomCache.fill?.isConnected) _tickDomCache.fill = $("#progress-fill");
  if (!_tickDomCache.thumb?.isConnected) _tickDomCache.thumb = $("#progress-thumb");

  if (_tickDomCache.timeCur) _tickDomCache.timeCur.textContent = fmtTime(cur);
  if (total > 0) {
    if (_tickDomCache.timeTot) _tickDomCache.timeTot.textContent = fmtTime(total);
    const pct = Math.max(0, Math.min(100, (cur / total) * 100));
    if (_tickDomCache.fill) _tickDomCache.fill.style.width = `${pct}%`;
    if (_tickDomCache.thumb) _tickDomCache.thumb.style.left = `${pct}%`;
    syncMediaPositionState(cur, total, false);
  }

  // Sync lyrics highlight (with per-track user timing offset support) for Now Playing & Mini-Player
  const lines = appState.lyricsData.synced || [];
  let idx = appState.activeLyricIdx;
  if (lines.length) {
    const adjCur = cur + (appState.lyricsData.offset || 0);
    idx = -1;
    for (let i = 0; i < lines.length; i++) {
      if (adjCur >= lines[i].time - 0.15) idx = i;
      else break;
    }
    if (idx !== appState.activeLyricIdx) {
      appState.activeLyricIdx = idx;
      if (appState.view === "nowplaying" && appState.lyricsMode === "synced") {
        const key = `${appState.lyricsTrackId || ""}:${lines.length}:${appState.lyricsBilingual || "off"}`;
        if (!_tickDomCache.lyricBox?.isConnected || _tickDomCache.lyricKey !== key) {
          _tickDomCache.lyricBox = $("#np-lyrics-box");
          _tickDomCache.lyricNodes = _tickDomCache.lyricBox ? Array.from(_tickDomCache.lyricBox.querySelectorAll(".lyric-line")) : [];
          _tickDomCache.lyricKey = key;
        }
        const nodes = _tickDomCache.lyricNodes;
        nodes.forEach((el, i) => {
          el.classList.toggle("active", i === idx);
          el.classList.toggle("past", i < idx);
        });
        if (idx >= 0 && nodes[idx]) {
          nodes[idx].scrollIntoView({ behavior: "smooth", block: "center" });
        }
      }
    }
  }
  window.__onPlaybackTickHook?.(cur, total, idx);
}

function updateBufferBar(deck) {
  if (!isFinite(deck.duration) || deck.duration <= 0 || !deck.buffered.length) return;
  const end = deck.buffered.end(deck.buffered.length - 1);
  const pct = Math.max(0, Math.min(100, (end / deck.duration) * 100));
  $("#progress-buffer").style.width = `${pct}%`;
}

function updateTransportUI() {
  const btn = $("#btn-play");
  const isPlaying = !player.active.paused && !player.active.ended;
  btn.classList.toggle("loading", player.isLoading);
  $("#icon-play").style.display = isPlaying ? "none" : "block";
  $("#icon-pause").style.display = isPlaying ? "block" : "none";

  $("#btn-shuffle").classList.toggle("active", appState.shuffle);
  const rep = $("#btn-repeat");
  rep.classList.toggle("active", appState.repeat !== "off");
  rep.classList.toggle("repeat-one", appState.repeat === "one");
  rep.title = `Lặp lại: ${appState.repeat === "off" ? "Tắt" : appState.repeat === "all" ? "Tất cả" : "1 bài"}`;

  const endBtn = $("#btn-endless");
  endBtn.classList.toggle("active", appState.endlessPlayback);
  endBtn.title = `Tự phát nối tiếp (Endless Radio): ${appState.endlessPlayback ? "Bật" : "Tắt"}`;

  if ("mediaSession" in navigator) {
    navigator.mediaSession.playbackState = isPlaying ? "playing" : "paused";
    const curTr = appState.queue[appState.currentIndex];
    syncMediaPositionState(player.active.currentTime || 0, player.active.duration || curTr?.duration || 0, true);
  }
  window.__onTransportStateChanged?.(isPlaying);
}

function updatePrefetchPill(state, text) {
  const pill = $("#prefetch-pill");
  if (!pill) return;
  pill.classList.remove("ready", "caching");
  pill.style.display = "none";
  const lbl = $("#prefetch-pill-text");
  if (lbl) lbl.textContent = text || "";
}

function updateLikeButton() {
  const tr = appState.queue[appState.currentIndex];
  $("#btn-like").classList.toggle("liked", !!(tr && appState.likedIds.has(tr.id)));
}

let likeRevision = 0;
let likeWrites = Promise.resolve();
let pendingLikeWrites = 0;

function setTrackLiked(track, liked) {
  if (liked) appState.likedIds.add(track.id); else appState.likedIds.delete(track.id);
  updateLikeButton();
  likeRevision += 1;
  pendingLikeWrites += 1;
  likeWrites = likeWrites.then(() => fetch("/api/rate", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ id: track.id, liked }),
  })).catch(() => {}).finally(() => { pendingLikeWrites -= 1; });
}

window.addEventListener("focus", async () => {
  if (pendingLikeWrites) return;
  const revision = likeRevision;
  try {
    const response = await api("/api/ratings");
    if (revision === likeRevision && Array.isArray(response.likedIds)) {
      appState.likedIds = new Set(response.likedIds);
      updateLikeButton();
    }
  } catch {}
});

/* ==========================================================================
   QUEUE PLAYBACK HELPERS
   ========================================================================== */
function playTracksList(tracks, startIndex = 0) {
  if (!tracks || !tracks.length) return;
  appState.queue = tracks.map((t) => ({ ...t }));
  const seed = appState.queue[startIndex];
  if (seed && seed.source !== "local" && !String(seed.id).startsWith("local::")) {
    appState.radioSeedTrack = { ...seed };
  }
  player.consecutiveErrors = 0;
  player.standbyTrackId = null;
  player.loadAndPlay(startIndex, { autoplay: true });
  renderQueueIfOpen();
}

async function playSearchTrackHybrid(track) {
  if (!track) return;
  appState.queue = [{ ...track }];
  if (track.source !== "local" && !String(track.id).startsWith("local::")) {
    appState.radioSeedTrack = { ...track };
  }
  player.consecutiveErrors = 0;
  player.standbyTrackId = null;
  player.loadAndPlay(0, { autoplay: true });
  renderQueueIfOpen();

  if (track.source === "local" || String(track.id).startsWith("local::")) return;
  const myToken = player.playToken;
  try {
    const q = new URLSearchParams({
      mode: "hybrid",
      limit: "18",
      title: track.title || "",
      artist: track.artist || "",
      duration: String(Math.round(Number(track.duration) || 0)),
    });
    const data = await api(`/api/radio/${encodeURIComponent(track.id)}?${q.toString()}`);
    if (player.playToken !== myToken) return;
    const seen = new Set(appState.queue.map((t) => t.id));
    const fresh = (data.tracks || []).filter((t) => t && t.id && !seen.has(t.id));
    if (fresh.length) {
      appState.queue.push(...fresh);
      scheduleSaveState();
      renderQueueIfOpen();
      player.triggerUpcomingPrefetch();
    }
  } catch {}
}

function addTrackToQueue(track, playNext = false) {
  if (!track) return;
  if (!appState.queue.length) {
    playTracksList([track], 0);
    return;
  }
  if (playNext) {
    appState.queue.splice(appState.currentIndex + 1, 0, { ...track });
    toast(`Đã xếp "${track.title}" phát kế tiếp`);
  } else {
    appState.queue.push({ ...track });
    toast(`Đã thêm "${track.title}" vào hàng đợi`);
  }
  player.triggerUpcomingPrefetch();
  scheduleSaveState();
  renderQueueIfOpen();
}

/* ==========================================================================
   NAVIGATION & VIEW RENDERERS
   ========================================================================== */
function navigate(view, param = null, pushHistory = true) {
  const viewChanged = appState.view !== view || JSON.stringify(appState.viewParam) !== JSON.stringify(param);
  appState.view = view;
  appState.viewParam = param;
  if (pushHistory) {
    appState.history = appState.history.slice(0, appState.historyPos + 1);
    appState.history.push({ view, param });
    appState.historyPos = appState.history.length - 1;
  }
  $("#btn-nav-back").disabled = appState.historyPos <= 0;
  $("#btn-nav-fwd").disabled = appState.historyPos >= appState.history.length - 1;

  $$(".sidebar .nav-item").forEach((el) => {
    el.classList.toggle("active", el.dataset.view === view);
  });
  $("#btn-lyrics-view").classList.toggle("active", view === "nowplaying");
  const mainStage = $("#main-stage");
  if (viewChanged && mainStage) mainStage.scrollTop = 0;
  renderCurrentView();
  const firstChild = mainStage?.firstElementChild;
  if (viewChanged && firstChild) {
    firstChild.classList.remove("view-enter");
    void firstChild.offsetWidth;
    firstChild.classList.add("view-enter");
  }
}

function renderCurrentView() {
  switch (appState.view) {
    case "nowplaying": renderNowPlayingView(); break;
    case "home": renderHomeView(); break;
    case "search": renderSearchView(); break;
    case "jam": window.__renderJamView ? window.__renderJamView() : renderHomeView(); break;
    case "playlists": renderLibraryGrid("playlists", "Playlists"); break;
    case "liked": renderCollectionView("liked", "LM"); break;
    case "albums": renderLibraryGrid("albums", "Albums"); break;
    case "artists": renderLibraryGrid("artists", "Artists"); break;
    case "recent": window.__renderRecentView ? window.__renderRecentView() : renderHomeView(); break;
    case "collection": renderCollectionView(appState.viewParam.kind, appState.viewParam.id); break;
    case "local": renderLocalTracksView(); break;
    case "downloads": window.__renderDownloadsEnhancedView ? window.__renderDownloadsEnhancedView() : renderDownloadsView(); break;
    case "stats": window.__renderStatsView ? window.__renderStatsView() : renderHomeView(); break;
    case "settings": renderSettingsView(); break;
    default: renderNowPlayingView();
  }
}

/* --- NOW PLAYING / LYRICS --- */
function renderNowPlayingView() {
  const tr = appState.queue[appState.currentIndex];
  const stage = $("#main-stage");
  if (!tr) {
    stage.innerHTML = `
      <div class="empty-state">
        <h2>Chưa có bài hát nào trong hàng đợi</h2>
        <p>Khám phá Home hoặc tìm kiếm bài hát yêu thích của bạn để bắt đầu nghe nhạc tức thì.</p>
        <div style="display:flex;gap:10px;margin-top:8px">
          <button class="primary-btn" onclick="navigate('home')">Mở Home</button>
          <button class="secondary-btn" onclick="navigate('search')">Tìm bài hát</button>
        </div>
      </div>`;
    return;
  }

  const ld = appState.lyricsData;
  const hasSynced = !!(ld.synced && ld.synced.length);
  const off = Number(ld.offset || 0);

  stage.innerHTML = `
    <div class="np-stage">
      <div class="np-top-bar">
        <div class="segmented">
          <button class="seg-btn ${appState.lyricsMode === "synced" ? "active" : ""}" data-lmode="synced">Synced</button>
          <button class="seg-btn ${appState.lyricsMode === "plain" ? "active" : ""}" data-lmode="plain">Plain</button>
        </div>
        <div class="np-corner-tools">
          <button class="icon-btn subtle np-tool-btn" id="btn-np-dsp" title="Audio Studio &amp; EQ">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><line x1="1" y1="14" x2="7" y2="14"/><line x1="9" y1="8" x2="15" y2="8"/><line x1="17" y1="16" x2="23" y2="16"/></svg>
          </button>
          <div class="lyrics-menu-wrap">
            <button class="icon-btn subtle np-tool-btn" id="btn-lyrics-menu" title="Tùy chọn lời bài hát (Song ngữ, lệch nhịp, tìm lời)">
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="1.5" fill="currentColor"/><circle cx="5" cy="12" r="1.5" fill="currentColor"/><circle cx="19" cy="12" r="1.5" fill="currentColor"/></svg>
            </button>
            <div id="np-lyrics-menu-pop" class="lyrics-menu-pop" style="display:none">
              <div class="lmp-head">
                <span>Lời bài hát</span>
                <span class="lmp-source">${esc(ld.source && ld.source !== "none" ? `${ld.source}${hasSynced ? ` • ${ld.synced.length} dòng` : ""}` : "Chưa có nguồn")}</span>
              </div>
              <div class="lmp-section">
                <div class="lmp-label">Song ngữ &amp; Phiên âm</div>
                <div class="lmp-seg">
                  ${[["off", "Tắt"], ["vi", "Tiếng Việt"], ["roman", "Phiên âm"], ["en", "English"]].map(([k, lbl]) =>
                    `<button class="lmp-seg-btn ${(appState.lyricsBilingual || "off") === k ? "active" : ""}" data-lmp-bi="${k}">${lbl}</button>`
                  ).join("")}
                </div>
              </div>
              ${hasSynced ? `
                <div class="lmp-section lmp-row">
                  <span class="lmp-label" style="margin:0">Lệch nhịp lời</span>
                  <div class="offset-pill" title="Chỉnh sớm/trễ nhịp lời (lưu riêng cho bài này)">
                    <button id="btn-off-minus">−</button>
                    <span id="lyric-offset-val" title="Bấm để đặt về 0.0s">${off >= 0 ? "+" : ""}${off.toFixed(1)}s</span>
                    <button id="btn-off-plus">+</button>
                  </div>
                </div>` : ""}
              <div class="lmp-sep"></div>
              <button class="lmp-action" id="btn-lyric-refresh">
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"/><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"/></svg>
                <span>Tìm lại lời tự động</span>
              </button>
              <button class="lmp-action" id="btn-lyric-search-open">
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/></svg>
                <span>Tìm &amp; chọn lời thủ công</span>
              </button>
            </div>
          </div>
        </div>
      </div>
      <div class="np-grid">
        <div class="np-art-col">
          <div class="np-cover-box" id="np-cover-box">
            ${(tr.thumbnail || ytFallbackThumb(tr)) ? `<img id="np-cover-img" alt="" />` : `<svg width="64" height="64" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.3" opacity="0.35"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>`}
          </div>
          <div class="np-viz-wrap" id="np-viz-wrap" style="${(appState.audioDsp?.visualizer === "off" || appState.audioDsp?.visualizer === "glow") ? "display:none" : ""}">
            <canvas id="np-viz-canvas" class="np-viz-canvas" width="320" height="34"></canvas>
          </div>
          <div class="np-title">${esc(tr.title)}</div>
          <div class="np-artist">${esc(tr.artist)}</div>
          <div id="np-next-chip" class="np-next-chip" title="Bấm để chuyển ngay bài tiếp theo"></div>
          <div id="np-jam-react-bar" class="np-jam-react-bar" style="display:none"></div>
        </div>
        <div id="np-lyrics-box" class="np-lyrics-col"></div>
      </div>
    </div>`;

  const npImg = $("#np-cover-img");
  if (npImg) {
    setImgWithFallback(npImg, tr, (src) => {
      npImg.classList.toggle("yt-crop", /i\.ytimg\.com\/vi\/.*\/hqdefault\.jpg/i.test(src || ""));
    });
  }
  // Call updateDspIndicator whenever Now Playing renders so #btn-np-dsp reflects live DSP state
  const btnNpDsp = $("#btn-np-dsp");
  if (btnNpDsp) {
    window.__updateDspIndicator?.();
    btnNpDsp.addEventListener("click", () => window.__openDspModal?.());
  }
  $("#np-cover-box")?.addEventListener("contextmenu", (e) => {
    window.__openTrackContextMenu?.(e, tr, { inNowPlaying: true });
  });

  const menuPop = $("#np-lyrics-menu-pop");
  $("#btn-lyrics-menu")?.addEventListener("click", (e) => {
    e.stopPropagation();
    if (!menuPop) return;
    menuPop.style.display = menuPop.style.display === "none" ? "flex" : "none";
  });
  menuPop?.addEventListener("click", (e) => e.stopPropagation());
  menuPop?.querySelectorAll("[data-lmp-bi]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const nextMode = btn.dataset.lmpBi;
      appState.lyricsBilingual = nextMode;
      appState.lyricsSubLines = [];
      scheduleSaveState();
      if (nextMode !== "off") window.__loadBilingualLyrics?.(appState.lyricsTrackId);
      menuPop.style.display = "none";
      renderNowPlayingView();
    });
  });

  $$(".seg-btn[data-lmode]").forEach((btn) => {
    btn.addEventListener("click", () => {
      appState.lyricsMode = btn.dataset.lmode;
      $$(".seg-btn[data-lmode]").forEach((b) => b.classList.toggle("active", b === btn));
      renderLyricsPanel();
    });
  });

  $("#btn-off-minus")?.addEventListener("click", () => adjustLyricsOffset(-0.5));
  $("#btn-off-plus")?.addEventListener("click", () => adjustLyricsOffset(0.5));
  $("#lyric-offset-val")?.addEventListener("click", () => adjustLyricsOffset(0));
  $$(".np-live-offset-bar [data-off]").forEach((btn) => {
    btn.addEventListener("click", () => adjustLyricsOffset(parseFloat(btn.dataset.off)));
  });
  $("#btn-lyric-refresh")?.addEventListener("click", async () => {
    const cur = appState.queue[appState.currentIndex];
    if (!cur) return;
    if (menuPop) menuPop.style.display = "none";
    toast("Đang tìm lại lời đồng bộ mới nhất...");
    _lyricsPrefetchedIds.delete(cur.id);
    try { await fetch(`/api/lyrics/override/${encodeURIComponent(cur.id)}`, { method: "DELETE" }); } catch {}
    appState.lyricsTrackId = null;
    appState.lyricsMode = "synced";
    fetchLyricsFor(cur);
  });
  $("#btn-lyric-search-open")?.addEventListener("click", () => {
    if (menuPop) menuPop.style.display = "none";
    appState.lyricsMode = appState.lyricsMode === "search" ? "synced" : "search";
    renderLyricsPanel();
  });

  $("#np-next-chip").addEventListener("click", () => player.next(true));
  updateNowPlayingNextChip();
  window.__renderNowPlayingJamReactions?.();
  renderLyricsPanel();
}

function updateNowPlayingNextChip() {
  const chip = $("#np-next-chip");
  if (!chip) return;
  const nextIdx = player.getNextIndex(false);
  if (nextIdx === -1 || nextIdx === appState.currentIndex) {
    chip.style.display = "none";
    return;
  }
  const nxt = appState.queue[nextIdx];
  chip.style.display = "inline-flex";
  chip.innerHTML = `<span class="np-next-lbl">Tiếp:</span><span class="np-next-title">${esc(nxt.title)}</span>`;
}

function cleanLyricsSearchQuery(rawTitle, rawArtist) {
  const stripNoise = (seg) => String(seg || "")
    .replace(/^\d{1,2}\s*[\.\-\s]\s*(?=[A-Za-zÀ-ỹ\u3040-\u9fff])/, "")
    .replace(/\s*[\(\[\【][^)\]\】]*[\)\]\】]/g, " ")
    .replace(/\s*[/\-–—]\s*(?:speed\s*up|sped\s*up|slowed|reverb|remix|cover|live|acoustic|official|m\/?v|lyrics?|audio|ver\.?|version|hd|4k|prod\.?|ft\.?|feat\.?).*$/i, "")
    .replace(/\b(?:official|m\/?v|music\s*video|lyrics?\s*video|lyrics?|audio|video|hd|4k|hq|1080p|720p|vietsub|engsub|karaoke|full\s*hd|full|visualizer|prod\.?|ft\.?|feat\.?)\b/gi, " ")
    .replace(/\s+/g, " ")
    .replace(/^[\s\-–—/|｜]+|[\s\-–—/|｜]+$/g, "");

  const raw = String(rawTitle || "").trim();
  let cleanT = "";
  if (raw.includes("|") || raw.includes("｜")) {
    const segs = raw.split(/[|｜]/).map((s) => s.trim()).filter(Boolean);
    for (const seg of segs) {
      const cand = stripNoise(seg);
      if (cand.length >= 2) { cleanT = cand; break; }
    }
  } else {
    cleanT = stripNoise(raw);
  }
  cleanT = cleanT.replace(/\s*[–—]\s*/g, " ").replace(/\s+-\s+/g, " ").replace(/\s+/g, " ").trim();

  const rawA = String(rawArtist || "").replace(/\s*-\s*Topic$/i, "").split(/[,&×]|feat\.?|ft\.?/i)[0].trim();
  const foldedA = rawA.toLowerCase().normalize("NFKD").replace(/[\u0300-\u036f]/g, "").replace(/đ/g, "d");
  const isGenericA = !rawA || /\b(?:tv|lyrics?|music|channel|official|vevo|beat|audio|records?|entertainment|media|studio|vibes?|chill|lofi|radio|mix|topic|vietsub|engsub|subteam|karaoke|cover|remix|nightcore|speed\s*up|sped\s*up|slowed|edm|nhac|am\s*nhac|moi\s*ngay|tong\s*hop|giai\s*tri|playlist|sound)\b/i.test(foldedA);

  if (!isGenericA && rawA && !cleanT.toLowerCase().includes(rawA.toLowerCase())) {
    return `${cleanT} ${rawA}`.trim();
  }
  return cleanT || rawA;
}

function renderLyricsPanel() {
  const box = $("#np-lyrics-box");
  if (!box) return;
  const ld = appState.lyricsData;
  const tr = appState.queue[appState.currentIndex];

  if (appState.lyricsMode === "search") {
    const defaultQ = cleanLyricsSearchQuery(tr?.title, tr?.artist);
    box.innerHTML = `
      <div class="lyric-picker-box">
        <div style="font-weight:700;font-size:15px">Tìm & chọn lời Synced (LRCLib + NetEase)</div>
        <div class="lyric-picker-row">
          <input id="lyric-picker-input" type="text" value="${esc(defaultQ)}" placeholder="Nhập tên bài hát sạch (vd: Chạy Ngay Đi Sơn Tùng)..." />
          <button id="lyric-picker-go" class="primary-btn" style="padding:0 16px">Tìm</button>
        </div>
        <div id="lyric-picker-list"><div class="setting-desc">Bấm Tìm để lấy danh sách lời đồng bộ từ LRCLib & NetEase.</div></div>
      </div>`;
    const inp = $("#lyric-picker-input");
    const runPickSearch = async () => {
      const q = inp.value.trim();
      const list = $("#lyric-picker-list");
      if (!q || !list) return;
      list.innerHTML = `<div class="setting-desc">Đang tìm "${esc(q)}" trên LRCLib & NetEase...</div>`;
      try {
        const res = await api(`/api/lyrics/search?q=${encodeURIComponent(q)}&duration=${tr?.duration || 0}`);
        const items = res.items || [];
        appState.lyricsSearchResults = items;
        if (!items.length) {
          list.innerHTML = `<div class="setting-desc">Không tìm thấy lời khớp. Thử rút gọn hoặc đổi từ khóa bài hát nhé.</div>`;
          return;
        }
        list.innerHTML = items.map((it, idx) => `
          <div class="lyric-cand" data-cidx="${idx}">
            <div class="lyric-cand-meta">
              <div class="lyric-cand-title">${esc(it.title)}</div>
              <div class="lyric-cand-sub">${esc(it.artist)}${it.duration ? ` • ${fmtTime(it.duration)}` : ""}</div>
            </div>
            <div class="lyric-cand-badges">
              <span class="badge-mini ${it.hasSynced ? "ready" : "idle"}">${it.hasSynced ? `SYNCED • ${it.lineCount}` : "PLAIN"}</span>
              <span class="badge-mini idle">${esc(it.source)}</span>
            </div>
          </div>`).join("");
        list.querySelectorAll(".lyric-cand").forEach((el) => {
          el.addEventListener("click", async () => {
            const pick = items[Number(el.dataset.cidx)];
            if (!pick || !tr) return;
            appState.lyricsData = {
              synced: pick.synced || [],
              plain: pick.plain || "",
              source: `${pick.source} (Custom)`,
              offset: 0,
              loading: false,
            };
            appState.lyricsMode = pick.hasSynced ? "synced" : "plain";
            appState.activeLyricIdx = -1;
            fetch("/api/lyrics/override", {
              method: "POST",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({
                trackId: tr.id,
                synced: pick.synced || [],
                plain: pick.plain || "",
                source: `${pick.source} (Custom)`,
                offset: 0,
              }),
            }).catch(() => {});
            toast(`Đã lưu lời bài hát từ ${pick.source}`);
            renderNowPlayingView();
          });
        });
      } catch {
        list.innerHTML = `<div class="setting-desc">Lỗi kết nối khi tìm lời.</div>`;
      }
    };
    $("#lyric-picker-go").addEventListener("click", runPickSearch);
    inp.addEventListener("keydown", (e) => { if (e.key === "Enter") runPickSearch(); });
    inp.focus();
    runPickSearch();
    return;
  }

  if (ld.loading) {
    box.innerHTML = `<div class="lyrics-empty">Đang tìm lời bài hát (LRCLib • NetEase • YTMusic)...</div>`;
    return;
  }
  if (appState.lyricsMode === "synced") {
    if (!ld.synced || !ld.synced.length) {
      // Auto-fallback to Plain lyrics immediately instead of an empty dead screen!
      if (ld.plain) {
        box.innerHTML = `
          <div class="plain-fallback-note">
            <span>Chưa có lời đồng bộ — đang tự hiện lời thường</span>
            <button class="chip-btn" id="btn-find-synced-inline">Tìm lời Synced</button>
          </div>
          <div class="lyrics-plain">${esc(ld.plain)}</div>`;
        $("#btn-find-synced-inline")?.addEventListener("click", () => {
          appState.lyricsMode = "search";
          renderLyricsPanel();
        });
        return;
      }
      box.innerHTML = `
        <div class="lyrics-empty">
          <span>Chưa tìm thấy lời đồng bộ cho bài này</span>
          <button class="chip-btn" id="btn-find-synced-empty">Tìm lời thủ công (LRCLib + NetEase)</button>
        </div>`;
      $("#btn-find-synced-empty")?.addEventListener("click", () => {
        appState.lyricsMode = "search";
        renderLyricsPanel();
      });
      return;
    }
    const subs = appState.lyricsBilingual !== "off" ? (appState.lyricsSubLines || []) : [];
    const loadingBanner = appState.lyricsBilingual !== "off" && appState.lyricsSubLoading
      ? `<div class="plain-fallback-note">Đang dịch / phiên âm lời bài hát...</div>`
      : "";
    box.innerHTML = loadingBanner + ld.synced
      .map((ln, i) => {
        const sub = subs[i] && subs[i].trim() && subs[i].trim().toLowerCase() !== (ln.text || "").trim().toLowerCase()
          ? `<span class="lyric-sub">${esc(subs[i])}</span>`
          : "";
        return `<div class="lyric-line ${i === appState.activeLyricIdx ? "active" : i < appState.activeLyricIdx ? "past" : ""}" data-t="${ln.time}">${esc(ln.text || "...")}${sub}</div>`;
      })
      .join("");
    $$("#np-lyrics-box .lyric-line").forEach((el) => {
      el.addEventListener("click", () => {
        const target = Math.max(0, parseFloat(el.dataset.t) - (appState.lyricsData.offset || 0));
        player.seekTo(target);
      });
    });
  } else {
    if (!ld.plain) {
      box.innerHTML = `
        <div class="lyrics-empty">
          <span>Chưa có lời cho bài hát này</span>
          <button class="chip-btn" id="btn-find-plain-empty">Tìm lời thủ công</button>
        </div>`;
      $("#btn-find-plain-empty")?.addEventListener("click", () => {
        appState.lyricsMode = "search";
        renderLyricsPanel();
      });
      return;
    }
    box.innerHTML = `<div class="lyrics-plain">${esc(ld.plain)}</div>`;
  }
}

const _prewarmedSet = new Set();
function prewarmIds(ids, mode = "resolve") {
  const clean = (ids || []).filter((id) => id && !String(id).startsWith("local::") && !_prewarmedSet.has(`${mode}:${id}`));
  if (!clean.length) return;
  clean.forEach((id) => _prewarmedSet.add(`${mode}:${id}`));
  fetch("/api/prewarm", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ ids: clean.slice(0, 4), mode }),
  }).catch(() => {});
}

function attachHoverPrewarm(el, trackId) {
  if (!el || !trackId || String(trackId).startsWith("local::")) return;
  let hoverTimer = null;
  el.addEventListener("mouseenter", () => {
    if (_prewarmedSet.has(`head:${trackId}`)) return;
    hoverTimer = setTimeout(() => prewarmIds([trackId], "head"), 75);
  });
  el.addEventListener("mouseleave", () => {
    if (hoverTimer) { clearTimeout(hoverTimer); hoverTimer = null; }
  });
}

/* --- HOME VIEW --- */
async function renderHomeView(forceRefresh = false) {
  const stage = $("#main-stage");
  if (!appState.homeSections || forceRefresh) {
    stage.innerHTML = `<div class="view-header"><div><h1 class="view-title">Home</h1><p class="view-subtitle">Đang tải toàn bộ đề xuất âm nhạc từ YouTube Music...</p></div></div>`;
    try {
      const data = await api(forceRefresh ? "/api/home?refresh=1" : "/api/home");
      appState.homeSections = data.sections || [];
    } catch {
      appState.homeSections = [];
    }
  }
  if (appState.view !== "home") return;

  const sections = [];
  if (appState.recentTracks && appState.recentTracks.length > 0) {
    sections.push({
      title: "Nghe gần đây",
      isRecent: true,
      items: appState.recentTracks.slice(0, 20).map((t) => ({ kind: "track", ...t })),
    });
  }
  sections.push(...(appState.homeSections || []));
  if (!sections.length) {
    stage.innerHTML = `<div class="empty-state"><h3>Không tải được trang Home</h3><button class="primary-btn" onclick="appState.homeSections=null;renderHomeView()">Thử lại</button></div>`;
    return;
  }

  const recent = (appState.recentTracks || []).filter((t) => t && t.id && t.title).slice(0, 6);
  const filteredSections = recent.length
    ? sections.filter((sec) => !/^(nghe gần đây|listen again|recently played)$/i.test(String(sec.title || "").trim()))
    : sections;
  stage.innerHTML = `
    <div class="home-editorial-head">
      <div>
        <div class="home-editorial-eyebrow">Sora Velvet Studio</div>
        <h1 class="home-editorial-title">Khám phá nhịp điệu <em>tinh tế</em></h1>
        <p class="home-editorial-sub">${appState.authenticated ? `Đã đồng bộ YouTube Music • ${sections.length} danh mục đề xuất cá nhân` : `Khám phá ${sections.length} danh mục tuyển chọn trên YouTube Music`}</p>
      </div>
      <div class="home-editorial-actions">
        <button class="chip-btn" id="btn-home-jam">Mở Sora Jam</button>
        <button class="secondary-btn" id="btn-refresh-home">Làm mới</button>
      </div>
    </div>
    <div id="home-mood-strip" class="mood-strip-host"></div>
    ${recent.length ? `
      <section class="section-block" style="margin-bottom:26px">
        <div class="section-heading">
          <span>Nghe gần đây</span>
          <button class="chip-btn" id="btn-home-recent-all">Xem tất cả</button>
        </div>
        <div class="home-recent-strip">
          ${recent.map((rt, rIdx) => {
            const fb = ytFallbackThumb(rt);
            const src = rt.thumbnail || fb;
            return `
              <button class="home-recent-pill" data-hrecent="${rIdx}" title="Phát ${esc(rt.title)}">
                ${src ? `<img src="${esc(src)}" loading="lazy" alt="" onerror="if('${esc(fb)}' && this.src!=='${esc(fb)}') this.src='${esc(fb)}'; else this.style.visibility='hidden'" />` : ""}
                <div class="home-recent-meta">
                  <div class="home-recent-title">${esc(rt.title)}</div>
                  <div class="home-recent-artist">${esc(rt.artist || "Sora")}</div>
                </div>
              </button>`;
          }).join("")}
        </div>
      </section>
    ` : ""}
    ${filteredSections.map((sec, sIdx) => `
      <section class="section-block">
        <div class="section-heading">
          <span>${esc(sec.title)}</span>
          <div class="shelf-nav-group">
            <span class="shelf-count-tag">${Math.min(20, sec.items.length)} mục</span>
            <button class="shelf-nav-btn" data-shelf-prev="${sIdx}" title="Cuộn trái">‹</button>
            <button class="shelf-nav-btn" data-shelf-next="${sIdx}" title="Cuộn phải">›</button>
          </div>
        </div>
        <div class="media-shelf-scroll" id="home-shelf-${sIdx}">
          ${sec.items.slice(0, 20).map((it, iIdx) => {
            const fb = ytFallbackThumb(it);
            const src = it.thumbnail || fb;
            return `
            <div class="media-tile" data-sec="${sIdx}" data-idx="${iIdx}">
              <div class="tile-cover ${it.kind === "artist" ? "round" : ""}">
                ${src ? `<img src="${esc(src)}" loading="lazy" alt="" onerror="if('${esc(fb)}' && this.src!=='${esc(fb)}') this.src='${esc(fb)}'; else this.style.visibility='hidden'" />` : ""}
                <button class="tile-play-fab" title="Phát">
                  <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor"><polygon points="6 4 20 12 6 20 6 4"/></svg>
                </button>
              </div>
              <div class="tile-title">${esc(it.title)}</div>
              <div class="tile-sub">${esc(it.artist || it.subtitle || it.kind)}</div>
            </div>`;
          }).join("")}
        </div>
      </section>
    `).join("")}`;

  $("#btn-refresh-home").addEventListener("click", () => {
    renderHomeView(true);
  });
  $("#btn-home-jam")?.addEventListener("click", () => navigate("jam"));
  $("#btn-home-recent-all")?.addEventListener("click", () => navigate("recent"));
  $$(".home-recent-pill[data-hrecent]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const idx = Number(btn.dataset.hrecent);
      if (recent[idx]) {
        playTracksList(recent, idx);
        navigate("nowplaying");
      }
    });
  });

  $$(".shelf-nav-btn[data-shelf-prev]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const shelf = $(`#home-shelf-${btn.dataset.shelfPrev}`);
      if (shelf) shelf.scrollBy({ left: -560, behavior: "smooth" });
    });
  });
  $$(".shelf-nav-btn[data-shelf-next]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const shelf = $(`#home-shelf-${btn.dataset.shelfNext}`);
      if (shelf) shelf.scrollBy({ left: 560, behavior: "smooth" });
    });
  });

  const homeTrackIds = [];
  $$(".media-tile").forEach((el) => {
    const sec = filteredSections[Number(el.dataset.sec)];
    if (!sec) return;
    const item = sec.items[Number(el.dataset.idx)];
    if (item?.kind === "track") {
      if (homeTrackIds.length < 4) homeTrackIds.push(item.id);
      attachHoverPrewarm(el, item.id);
      el.addEventListener("contextmenu", (e) => {
        window.__openTrackContextMenu?.(e, item, {});
      });
    }
    el.addEventListener("click", () => {
      if (item.kind === "track") {
        const sectionTracks = sec.items.filter((x) => x.kind === "track");
        const startIdx = sectionTracks.findIndex((x) => x.id === item.id);
        playTracksList(sectionTracks, Math.max(0, startIdx));
        navigate("nowplaying");
      } else {
        navigate("collection", { kind: item.kind, id: item.id });
      }
    });
  });
  if (homeTrackIds.length) prewarmIds(homeTrackIds, "resolve");
  window.__renderHomeMoodStrip?.();
}

/* --- SEARCH VIEW --- */
let searchDebounce = null;
let searchSeq = 0;
function renderSearchView() {
  const stage = $("#main-stage");
  stage.innerHTML = `
    <div class="view-header"><div><h1 class="view-title">Search</h1></div></div>
    <div class="search-bar-wrap">
      <div class="search-input-box">
        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/></svg>
        <input id="search-input" type="text" placeholder="Nhập tên bài hát, nghệ sĩ, hoặc dán link YouTube..." value="${esc(appState.searchQuery)}" />
      </div>
      <div class="filter-pills">
        ${[["songs", "YouTube Music"], ["youtube", "YouTube (Mọi video/remix)"], ["albums", "Albums"], ["artists", "Artists"], ["playlists", "Playlists"]].map(([k, lbl]) =>
          `<button class="filter-pill ${appState.searchFilter === k ? "active" : ""}" data-sf="${k}">${lbl}</button>`
        ).join("")}
      </div>
    </div>
    <div id="search-results"></div>`;

  const inp = $("#search-input");
  inp.focus();
  inp.setSelectionRange(inp.value.length, inp.value.length);

  inp.addEventListener("input", () => {
    appState.searchQuery = inp.value;
    clearTimeout(searchDebounce);
    searchDebounce = setTimeout(runSearch, 350);
  });
  inp.addEventListener("keydown", (e) => {
    if (e.key === "Enter") { clearTimeout(searchDebounce); runSearch(); }
  });

  $$(".filter-pill").forEach((btn) => {
    btn.addEventListener("click", () => {
      appState.searchFilter = btn.dataset.sf;
      $$(".filter-pill").forEach((b) => b.classList.toggle("active", b === btn));
      runSearch();
    });
  });

  renderSearchResults();
}

async function runSearch() {
  const q = appState.searchQuery.trim();
  const box = $("#search-results");
  const mySeq = ++searchSeq;
  if (!q) {
    appState.searchResults = [];
    if (box) box.innerHTML = `<div class="empty-state">Nhập từ khóa để tìm nhạc trên YouTube / YouTube Music</div>`;
    return;
  }
  if (box) box.innerHTML = `<div class="empty-state">Đang tìm "${esc(q)}"...</div>`;
  try {
    const data = await api(`/api/search?q=${encodeURIComponent(q)}&filter=${encodeURIComponent(appState.searchFilter)}`);
    if (mySeq !== searchSeq) return; // Ignore stale out-of-order response
    appState.searchResults = data.items || [];
    if (!appState.searchResults.length && data.error) {
      if (box) box.innerHTML = `<div class="empty-state">Lỗi tìm kiếm: ${esc(data.error)}</div>`;
      return;
    }
    if (appState.view === "search") renderSearchResults();
  } catch {
    if (mySeq !== searchSeq) return;
    if (box) box.innerHTML = `<div class="empty-state">Lỗi tìm kiếm, vui lòng thử lại.</div>`;
  }
}

function renderSearchResults() {
  const box = $("#search-results");
  if (!box) return;
  const items = appState.searchResults;
  if (!items.length) {
    box.innerHTML = `<div class="empty-state">${appState.searchQuery ? "Không tìm thấy kết quả phù hợp" : "Gõ tên bài hát hoặc nghệ sĩ để tìm kiếm nhanh"}</div>`;
    return;
  }
  if (appState.searchFilter === "songs" || appState.searchFilter === "youtube" || (items[0] && items[0].kind === "track")) {
    renderTrackTable(box, items, { hybridRadio: true });
  } else {
    box.innerHTML = `<div class="media-shelf">${items.map((it, idx) => {
      const fb = ytFallbackThumb(it);
      const src = it.thumbnail || fb;
      return `
      <div class="media-tile" data-sidx="${idx}">
        <div class="tile-cover ${it.kind === "artist" ? "round" : ""}">
          ${src ? `<img src="${esc(src)}" loading="lazy" alt="" onerror="if('${esc(fb)}' && this.src!=='${esc(fb)}') this.src='${esc(fb)}'; else this.style.visibility='hidden'" />` : ""}
          <button class="tile-play-fab" title="Mở">
            <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor"><polygon points="6 4 20 12 6 20 6 4"/></svg>
          </button>
        </div>
        <div class="tile-title">${esc(it.title)}</div>
        <div class="tile-sub">${esc(it.subtitle || it.kind)}</div>
      </div>`;
    }).join("")}</div>`;
    $$("#search-results .media-tile").forEach((el) => {
      el.addEventListener("click", () => {
        const it = items[Number(el.dataset.sidx)];
        navigate("collection", { kind: it.kind, id: it.id });
      });
    });
  }
}

/* --- LIBRARY GRIDS (Playlists / Albums / Artists) --- */
async function renderLibraryGrid(kind, title) {
  const stage = $("#main-stage");
  stage.innerHTML = `<div class="view-header"><div><h1 class="view-title">${title}</h1><p class="view-subtitle">Đang tải thư viện YouTube Music...</p></div></div>`;
  try {
    const data = await api(`/api/library/${kind}`);
    if (appState.view !== kind) return;
    const items = data.items || [];
    const createBtnHtml = kind === "playlists"
      ? `<button class="primary-btn" id="btn-create-playlist">+ Tạo Playlist</button>`
      : "";
    if (!items.length) {
      stage.innerHTML = `
        <div class="view-header">
          <div><h1 class="view-title">${title}</h1><p class="view-subtitle">${data.authenticated ? "Thư viện hiện đang trống." : "Chưa tìm thấy phiên đăng nhập YouTube Music."}</p></div>
          ${createBtnHtml}
        </div>
        <div class="empty-state"><h3>Chưa có ${title} nào</h3><p>${kind === "playlists" ? "Bấm + Tạo Playlist để tạo danh sách phát mới (cục bộ hoặc đồng bộ YouTube Music)." : "Thư viện hiện đang trống."}</p></div>`;
      $("#btn-create-playlist")?.addEventListener("click", () => window.__openCreatePlaylistModal?.());
      return;
    }
    stage.innerHTML = `
      <div class="view-header">
        <div><h1 class="view-title">${title}</h1><p class="view-subtitle">${items.length} mục${kind === "playlists" ? " (Local & YouTube Music)" : " từ YouTube Music"}</p></div>
        ${createBtnHtml}
      </div>
      <div class="media-shelf">${items.map((it, idx) => {
        const fb = ytFallbackThumb(it);
        const src = it.thumbnail || fb;
        return `
        <div class="media-tile" data-lidx="${idx}">
          <div class="tile-cover ${it.kind === "artist" ? "round" : ""}">
            ${src ? `<img src="${esc(src)}" loading="lazy" alt="" onerror="if('${esc(fb)}' && this.src!=='${esc(fb)}') this.src='${esc(fb)}'; else this.style.visibility='hidden'" />` : ""}
            <button class="tile-play-fab"><svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor"><polygon points="6 4 20 12 6 20 6 4"/></svg></button>
          </div>
          <div class="tile-title">${esc(it.title)}</div>
          <div class="tile-sub">${kind === "playlists" ? `<span class="pl-badge ${it.isLocal ? "local" : "ytm"}" style="margin-right:5px">${it.isLocal ? "Local" : "YTM"}</span>` : ""}${esc(it.subtitle || "")}</div>
        </div>`;
      }).join("")}</div>`;
    $("#btn-create-playlist")?.addEventListener("click", () => window.__openCreatePlaylistModal?.());
    $$(".media-tile").forEach((el) => {
      el.addEventListener("click", () => {
        const it = items[Number(el.dataset.lidx)];
        navigate("collection", { kind: it.kind, id: it.id });
      });
    });
  } catch {
    stage.innerHTML = `<div class="empty-state">Không thể tải ${title}</div>`;
  }
}

/* --- COLLECTION (Playlist / Album / Artist / Liked Songs) --- */
async function renderCollectionView(kind, id) {
  const stage = $("#main-stage");
  stage.innerHTML = `<div class="empty-state">Đang tải danh sách bài hát...</div>`;
  const endpoint =
    kind === "liked" ? "/api/library/liked" :
    kind === "album" ? `/api/album/${encodeURIComponent(id)}` :
    kind === "artist" ? `/api/artist/${encodeURIComponent(id)}` :
    `/api/playlist/${encodeURIComponent(id)}`;
  try {
    const col = await api(endpoint);
    const tracks = col.tracks || [];
    const isEditablePl = (kind === "playlist") && (col.isLocal || col.editable);
    stage.innerHTML = `
      <div class="collection-hero">
        ${col.thumbnail ? `<img class="collection-cover" src="${esc(col.thumbnail)}" alt="" />` : `<div class="collection-cover"></div>`}
        <div class="collection-info">
          <div class="nav-section-label" style="padding:0 0 6px">${esc(col.isLocal ? "LOCAL PLAYLIST" : kind.toUpperCase())}</div>
          <h1>${esc(col.title)}</h1>
          <div class="view-subtitle">${esc(col.subtitle || `${tracks.length} tracks`)}</div>
          <div class="collection-actions" style="flex-wrap:wrap">
            <button class="primary-btn" id="btn-col-play">Phát tất cả</button>
            <button class="secondary-btn" id="btn-col-shuffle">Trộn bài</button>
            ${tracks.some((t) => t.source !== "local") ? `<button class="secondary-btn" id="btn-col-dl-all" title="Tải toàn bộ bài hát kèm tag tên/ca sĩ & bìa album">Tải cả danh sách</button>` : ""}
            ${isEditablePl ? `<button class="secondary-btn" id="btn-col-edit">Sửa</button><button class="danger-btn" id="btn-col-del">Xóa Playlist</button>` : ""}
          </div>
        </div>
      </div>
      <div id="col-tracks"></div>`;
    $("#btn-col-play").addEventListener("click", () => {
      appState.shuffle = false;
      playTracksList(tracks, 0);
    });
    $("#btn-col-shuffle").addEventListener("click", () => {
      appState.shuffle = true;
      playTracksList(tracks, Math.floor(Math.random() * Math.max(1, tracks.length)));
    });
    $("#btn-col-dl-all")?.addEventListener("click", () => {
      window.__startBatchDownload?.(col.title || "Playlist", tracks);
    });
    $("#btn-col-edit")?.addEventListener("click", () => {
      window.__openEditPlaylistModal?.(col);
    });
    $("#btn-col-del")?.addEventListener("click", async () => {
      try {
        await api(`/api/playlists/${encodeURIComponent(col.id)}`, { method: "DELETE" });
        toast(`Đã xóa playlist "${col.title}"`);
        navigate("playlists");
      } catch {
        toast("Không xóa được playlist");
      }
    });
    renderTrackTable($("#col-tracks"), tracks, {
      playlistId: isEditablePl ? col.id : null,
    });
  } catch {
    stage.innerHTML = `<div class="empty-state">Không tải được danh sách bài hát.</div>`;
  }
}

/* --- LOCAL TRACKS & DOWNLOADS --- */
async function renderLocalTracksView() {
  const stage = $("#main-stage");
  stage.innerHTML = `<div class="empty-state">Đang quét nhạc trên máy...</div>`;
  const data = await api("/api/local-tracks");
  const tracks = data.tracks || [];
  stage.innerHTML = `
    <div class="view-header">
      <div>
        <h1 class="view-title">Local Tracks</h1>
        <p class="view-subtitle">${tracks.length} bài hát từ ${esc((data.folders || []).join(", ")) || "chưa chọn thư mục"}</p>
      </div>
      <button class="secondary-btn" id="btn-add-folder">+ Thêm thư mục nhạc</button>
    </div>
    <div id="local-tracks-list"></div>`;
  $("#btn-add-folder").addEventListener("click", async () => {
    if (window.pywebview?.api?.add_local_folder) {
      await window.pywebview.api.add_local_folder();
      renderLocalTracksView();
    }
  });
  if (tracks.length) renderTrackTable($("#local-tracks-list"), tracks);
  else $("#local-tracks-list").innerHTML = `<div class="empty-state">Chưa thấy file nhạc nào trong thư mục Music.</div>`;
}

async function renderDownloadsView() {
  const stage = $("#main-stage");
  const data = await api("/api/downloads");
  const tracks = data.tracks || [];
  stage.innerHTML = `
    <div class="view-header">
      <div>
        <h1 class="view-title">Downloads</h1>
        <p class="view-subtitle">${tracks.length} bài đã tải tại ${esc(data.folder)}</p>
      </div>
      <button class="secondary-btn" id="btn-open-dl-folder">Mở thư mục tải về</button>
    </div>
    <div id="dl-tracks-list"></div>`;
  $("#btn-open-dl-folder").addEventListener("click", () => {
    if (window.pywebview?.api?.open_downloads_folder) window.pywebview.api.open_downloads_folder();
  });
  if (tracks.length) renderTrackTable($("#dl-tracks-list"), tracks);
  else $("#dl-tracks-list").innerHTML = `<div class="empty-state">Chưa tải bài hát nào. Bấm nút Tải về ở thanh phát nhạc để lưu nhạc offline.</div>`;
}

function renderAvatarInner(avatarUrl, fallbackText = "S") {
  const url = String(avatarUrl || "").trim();
  if (url.startsWith("data:image/") || url.startsWith("https://")) {
    return `<img src="${esc(url)}" alt="" />`;
  }
  return esc(String(fallbackText || "S").slice(0, 1).toUpperCase());
}
window.__renderAvatarInner = renderAvatarInner;

async function encodeAvatarFile(file) {
  if (!file) throw new Error("Chưa chọn ảnh");
  const url = URL.createObjectURL(file);
  try {
    const img = await new Promise((resolve, reject) => {
      const i = new Image();
      i.onload = () => resolve(i);
      i.onerror = () => reject(new Error("Không đọc được file ảnh"));
      i.src = url;
    });
    const size = 128;
    const canvas = document.createElement("canvas");
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext("2d");
    const sw = img.naturalWidth || img.width || size;
    const sh = img.naturalHeight || img.height || size;
    const side = Math.min(sw, sh);
    const sx = Math.max(0, Math.round((sw - side) / 2));
    const sy = Math.max(0, Math.round((sh - side) / 2));
    ctx.drawImage(img, sx, sy, side, side, 0, 0, size, size);
    for (const q of [0.84, 0.72, 0.58, 0.45]) {
      const dataUrl = canvas.toDataURL("image/jpeg", q);
      if (dataUrl.length <= 15500) return dataUrl;
    }
    throw new Error("Ảnh quá phức tạp — vui lòng chọn ảnh nhẹ hơn");
  } finally {
    URL.revokeObjectURL(url);
  }
}

function updateAccountUI() {
  const btn = $("#sidebar-ytm-btn");
  const lbl = $("#sidebar-ytm-label");
  if (btn && lbl) {
    btn.classList.toggle("connected", !!appState.authenticated);
    lbl.textContent = appState.authenticated ? "YouTube • Đã kết nối" : "Đăng nhập YouTube";
  }
  const cBtn = $("#sidebar-cloud-btn");
  const cLbl = $("#sidebar-cloud-label");
  const cAv = $("#sidebar-cloud-avatar");
  if (cBtn && cLbl && cAv) {
    const acct = appState.cloud?.account;
    const avatar = appState.profileAvatar || acct?.avatar || "";
    cBtn.classList.toggle("connected", !!appState.cloud?.signedIn);
    if (appState.cloud?.signedIn && acct) {
      cAv.innerHTML = renderAvatarInner(avatar, acct.initial || acct.displayName || "S");
      cLbl.textContent = acct.displayName || acct.email || "Sora Cloud";
    } else {
      cAv.innerHTML = renderAvatarInner(avatar, "S");
      cLbl.textContent = "Đăng nhập Sora Cloud";
    }
  }
}

async function refreshCloudStatus(renderIfSettings = false) {
  try {
    const st = await api("/api/cloud/status");
    appState.cloud = st;
    if (st?.account?.avatar) {
      appState.profileAvatar = st.account.avatar;
    }
    updateAccountUI();
    if (renderIfSettings && appState.view === "settings") {
      renderSettingsView();
    }
  } catch {}
}

function buildSoraCloudCardHtml() {
  const c = appState.cloud || {};
  const acct = c.account;
  const activeAvatar = appState.profileAvatar || acct?.avatar || "";
  if (c.signedIn && acct) {
    const lastSyncText = acct.lastSyncAt
      ? `${new Date(acct.lastSyncAt * 1000).toLocaleString("vi-VN")}${acct.lastSyncSummary ? ` • ${acct.lastSyncSummary}` : ""}`
      : "Chưa đồng bộ lần nào";
    const provLabel = acct.provider === "google" ? "Google" : "Email";
    return `
      <div class="setting-panel cloud-account-panel">
        <div class="setting-row" style="align-items:flex-start">
          <div style="display:flex;align-items:center;gap:14px;min-width:0;flex:1">
            <div class="cloud-profile-avatar" id="cloud-profile-avatar-preview">${renderAvatarInner(activeAvatar, acct.initial || acct.displayName || "S")}</div>
            <div class="cloud-avatar-editor" style="min-width:0;flex:1">
              <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
                <strong>${esc(acct.displayName || "Sora User")}</strong>
                <span class="badge-mini ready">${provLabel}</span>
              </div>
              <div class="setting-desc">${esc(acct.email || "")}</div>
              <div class="setting-desc" style="margin-top:1px" id="cloud-sync-summary">${c.syncing ? "Đang đồng bộ…" : `Đồng bộ: ${esc(lastSyncText)}`}</div>
              <div class="cloud-avatar-actions">
                <input type="file" id="cloud-avatar-file" accept="image/png,image/jpeg,image/webp" hidden />
                <button type="button" class="chip-btn" id="btn-cloud-avatar-pick">Đổi ảnh đại diện</button>
                ${activeAvatar ? `<button type="button" class="chip-btn danger-subtle" id="btn-cloud-avatar-clear">Xóa ảnh</button>` : ""}
              </div>
            </div>
          </div>
          <div style="display:flex;gap:8px;flex-wrap:wrap;flex-shrink:0">
            <button class="primary-btn" id="btn-cloud-sync-now" ${c.syncing ? "disabled" : ""}>${c.syncing ? "Đang đồng bộ…" : "Đồng bộ ngay"}</button>
            <button class="secondary-btn" id="btn-cloud-logout">Đăng xuất</button>
          </div>
        </div>
        <div class="cloud-name-edit-row">
          <input id="cloud-edit-display-name" class="modal-input" maxlength="60" placeholder="Tên hiển thị" value="${esc(acct.displayName || "")}" />
          <button type="button" class="secondary-btn" id="btn-cloud-save-profile">Lưu tên &amp; ảnh</button>
        </div>
        <div class="setting-row" style="margin-top:8px">
          <div>
            <div><strong>Tự động đồng bộ thư viện YouTube Music lên Sora Cloud</strong></div>
            <div class="setting-desc">Đăng nhập cùng tài khoản Google trên Sora Mobile sẽ tự nhận Likes, Playlist, Album &amp; Nghệ sĩ từ PC (${c.ytmAuthenticated ? "YouTube Music đã kết nối" : "chưa đăng nhập YTM trên PC"})</div>
          </div>
          <label class="switch"><input id="set-cloud-mirror-ytm" type="checkbox" ${acct.autoMirrorYtm !== false ? "checked" : ""} /><span class="switch-slider"></span></label>
        </div>
        ${c.lastError ? `<div class="setting-desc" style="color:#fca5a5;margin-top:6px">Lỗi gần nhất: ${esc(c.lastError)}</div>` : ""}
        <details style="margin-top:8px">
          <summary class="setting-desc" style="cursor:pointer">Quản lý tài khoản</summary>
          <div style="margin-top:8px"><button class="danger-btn" id="btn-cloud-delete">Xóa tài khoản Sora Cloud vĩnh viễn</button></div>
        </details>
      </div>`;
  }
  return `
    <div class="setting-panel cloud-account-panel">
      <div class="setting-row" style="align-items:flex-start">
        <div style="display:flex;align-items:center;gap:12px">
          <div class="cloud-profile-avatar" id="cloud-profile-avatar-preview">${renderAvatarInner(activeAvatar, "S")}</div>
          <div>
            <h3>Tài khoản Sora &amp; Đồng bộ PC ↔ Mobile</h3>
            <div class="setting-desc">Đăng nhập cùng tài khoản <strong>Google</strong> hoặc <strong>Email Sora</strong> với điện thoại để đồng bộ 2 chiều Likes, Playlist, Album, Ảnh đại diện &amp; Cài đặt.</div>
            <div class="cloud-avatar-actions" style="margin-top:6px">
              <input type="file" id="cloud-avatar-file" accept="image/png,image/jpeg,image/webp" hidden />
              <button type="button" class="chip-btn" id="btn-cloud-avatar-pick">Chọn ảnh đại diện</button>
              ${activeAvatar ? `<button type="button" class="chip-btn danger-subtle" id="btn-cloud-avatar-clear">Xóa ảnh</button>` : ""}
            </div>
          </div>
        </div>
        <button class="primary-btn cloud-google-btn" id="btn-cloud-google-login">Tiếp tục với Google</button>
      </div>
      <div id="cloud-google-wait" class="cloud-wait-row" style="display:none">
        <span class="setting-desc" id="cloud-google-wait-text">Đang mở trình duyệt để chọn tài khoản Google…</span>
        <button class="secondary-btn" id="btn-cloud-google-cancel" style="padding:4px 10px">Hủy</button>
      </div>
      <div class="cloud-email-grid">
        <input id="cloud-inp-name" class="modal-input" placeholder="Tên hiển thị (khi đăng ký)" />
        <input id="cloud-inp-email" class="modal-input" type="email" placeholder="Email" />
        <input id="cloud-inp-pass" class="modal-input" type="password" placeholder="Mật khẩu (tối thiểu 6 ký tự)" />
      </div>
      <div style="display:flex;gap:8px;flex-wrap:wrap;margin-top:8px;align-items:center">
        <button class="secondary-btn" id="btn-cloud-login">Đăng nhập Email</button>
        <button class="secondary-btn" id="btn-cloud-signup">Đăng ký mới</button>
        <button class="chip-btn" id="btn-cloud-reset">Quên mật khẩu</button>
        <span id="cloud-auth-msg" class="setting-desc" style="margin-left:auto"></span>
      </div>
    </div>`;
}

function wireSoraCloudControls(rootEl, onDone) {
  if (!rootEl) return;
  const setMsg = (txt, isErr = false) => {
    const el = rootEl.querySelector("#cloud-auth-msg");
    if (el) { el.textContent = txt; el.style.color = isErr ? "#fca5a5" : "var(--text-secondary)"; }
  };
  const saveProfilePatch = async ({ displayName, profileAvatar }) => {
    const payload = {};
    if (displayName !== undefined) payload.displayName = displayName;
    if (profileAvatar !== undefined) payload.profileAvatar = profileAvatar;
    if (appState.cloud?.signedIn) {
      const r = await api("/api/cloud/profile", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      if (r.status) appState.cloud = r.status;
      if (profileAvatar !== undefined) appState.profileAvatar = r.profileAvatar || "";
    } else {
      if (profileAvatar !== undefined) appState.profileAvatar = profileAvatar || "";
      await fetch("/api/state", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ profileAvatar: appState.profileAvatar }),
      });
    }
    updateAccountUI();
    window.__refreshJamStatus?.();
  };
  rootEl.querySelector("#btn-cloud-avatar-pick")?.addEventListener("click", () => {
    rootEl.querySelector("#cloud-avatar-file")?.click();
  });
  rootEl.querySelector("#cloud-avatar-file")?.addEventListener("change", async (e) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const dataUrl = await encodeAvatarFile(file);
      await saveProfilePatch({ profileAvatar: dataUrl });
      toast("Đã cập nhật ảnh đại diện!");
      if (onDone) onDone("profile");
    } catch (err) {
      toast(err?.message || "Không cập nhật được ảnh đại diện");
    }
  });
  rootEl.querySelector("#btn-cloud-avatar-clear")?.addEventListener("click", async () => {
    try {
      await saveProfilePatch({ profileAvatar: "" });
      toast("Đã xóa ảnh đại diện");
      if (onDone) onDone("profile");
    } catch (err) {
      toast(err?.message || "Không xóa được ảnh đại diện");
    }
  });
  rootEl.querySelector("#btn-cloud-save-profile")?.addEventListener("click", async () => {
    const nameInp = rootEl.querySelector("#cloud-edit-display-name");
    const nextName = (nameInp?.value || "").trim();
    if (!nextName) {
      toast("Tên hiển thị không được để trống");
      return;
    }
    try {
      await saveProfilePatch({ displayName: nextName, profileAvatar: appState.profileAvatar || "" });
      toast("Đã lưu hồ sơ Sora Cloud");
      if (onDone) onDone("profile");
    } catch (err) {
      toast(err?.message || "Không lưu được hồ sơ");
    }
  });
  rootEl.querySelector("#btn-cloud-google-login")?.addEventListener("click", async () => {
    const waitBox = rootEl.querySelector("#cloud-google-wait");
    const waitTxt = rootEl.querySelector("#cloud-google-wait-text");
    if (waitBox) waitBox.style.display = "flex";
    if (waitTxt) waitTxt.textContent = "Đang mở trình duyệt để chọn tài khoản Google…";
    try {
      const start = await api("/api/cloud/google/start?open=1", { method: "POST" });
      if (waitTxt) waitTxt.textContent = "Hoàn tất đăng nhập trên trình duyệt vừa mở…";
      clearInterval(appState._cloudPollTimer);
      appState._cloudPollTimer = setInterval(async () => {
        try {
          const poll = await api(`/api/cloud/google/poll?flow=${encodeURIComponent(start.flow)}`);
          if (poll.status === "done") {
            clearInterval(appState._cloudPollTimer);
            appState._cloudPollTimer = null;
            await refreshCloudStatus(false);
            toast("Đã đăng nhập Google & bắt đầu đồng bộ Sora Cloud!");
            if (onDone) onDone();
          } else if (poll.status === "error" || poll.status === "expired") {
            clearInterval(appState._cloudPollTimer);
            appState._cloudPollTimer = null;
            if (waitBox) waitBox.style.display = "none";
            toast(poll.error || "Đăng nhập Google chưa hoàn tất.");
          }
        } catch {}
      }, 1500);
    } catch (err) {
      if (waitBox) waitBox.style.display = "none";
      toast(err.message || "Không mở được đăng nhập Google");
    }
  });
  rootEl.querySelector("#btn-cloud-google-cancel")?.addEventListener("click", () => {
    clearInterval(appState._cloudPollTimer);
    appState._cloudPollTimer = null;
    const waitBox = rootEl.querySelector("#cloud-google-wait");
    if (waitBox) waitBox.style.display = "none";
  });
  rootEl.querySelector("#btn-cloud-login")?.addEventListener("click", async () => {
    const email = (rootEl.querySelector("#cloud-inp-email")?.value || "").trim();
    const password = rootEl.querySelector("#cloud-inp-pass")?.value || "";
    setMsg("Đang đăng nhập…");
    try {
      const r = await api("/api/cloud/login", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ email, password }) });
      appState.cloud = r.status;
      updateAccountUI();
      toast("Đã đăng nhập Sora Cloud!");
      if (onDone) onDone();
    } catch (err) {
      setMsg(err.message || "Đăng nhập thất bại", true);
    }
  });
  rootEl.querySelector("#btn-cloud-signup")?.addEventListener("click", async () => {
    const displayName = (rootEl.querySelector("#cloud-inp-name")?.value || "").trim();
    const email = (rootEl.querySelector("#cloud-inp-email")?.value || "").trim();
    const password = rootEl.querySelector("#cloud-inp-pass")?.value || "";
    setMsg("Đang tạo tài khoản…");
    try {
      const r = await api("/api/cloud/signup", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ email, password, displayName }) });
      appState.cloud = r.status;
      updateAccountUI();
      toast("Đã tạo tài khoản Sora Cloud!");
      if (onDone) onDone();
    } catch (err) {
      setMsg(err.message || "Đăng ký thất bại", true);
    }
  });
  rootEl.querySelector("#btn-cloud-reset")?.addEventListener("click", async () => {
    const email = (rootEl.querySelector("#cloud-inp-email")?.value || "").trim();
    if (!email) { setMsg("Nhập email trước để nhận link đặt lại mật khẩu.", true); return; }
    try {
      await api("/api/cloud/reset-password", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ email }) });
      setMsg("Đã gửi email đặt lại mật khẩu!");
    } catch (err) {
      setMsg(err.message || "Không gửi được email", true);
    }
  });
  rootEl.querySelector("#set-cloud-mirror-ytm")?.addEventListener("change", async (e) => {
    try {
      appState.cloud = await api("/api/cloud/config", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ autoMirrorYtm: e.target.checked }) });
      toast(e.target.checked ? "Đã bật tự đồng bộ thư viện YouTube Music lên Sora Cloud" : "Đã tắt tự đồng bộ YouTube Music");
    } catch {}
  });
  rootEl.querySelector("#btn-cloud-sync-now")?.addEventListener("click", async (e) => {
    const btn = e.currentTarget;
    btn.disabled = true;
    btn.textContent = "Đang đồng bộ…";
    try {
      const r = await api("/api/cloud/sync", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" });
      if (r.status) appState.cloud = r.status;
      updateAccountUI();
      toast(`Đã đồng bộ: ${r.summary || "Hoàn tất"}`);
      // Pull updated liked/playlists state locally
      try {
        const st = await api("/api/state");
        appState.likedIds = new Set(st.likedIds || []);
        if (st.theme && st.theme !== appState.theme) applyTheme(st.theme, false);
        updateLikeButton();
      } catch {}
      if (onDone) onDone();
    } catch (err) {
      toast(err.message || "Đồng bộ thất bại");
      btn.disabled = false;
      btn.textContent = "Đồng bộ ngay";
    }
  });
  rootEl.querySelector("#btn-cloud-logout")?.addEventListener("click", async () => {
    const r = await api("/api/cloud/logout", { method: "POST" });
    appState.cloud = r.status;
    updateAccountUI();
    toast("Đã đăng xuất Sora Cloud (dữ liệu trên PC vẫn được giữ)");
    if (onDone) onDone();
  });
  rootEl.querySelector("#btn-cloud-delete")?.addEventListener("click", async () => {
    if (!confirm("Xóa vĩnh viễn tài khoản Sora Cloud và toàn bộ dữ liệu đồng bộ trên cloud?")) return;
    try {
      const r = await api("/api/cloud/delete", { method: "POST" });
      appState.cloud = r.status;
      updateAccountUI();
      toast("Đã xóa tài khoản Sora Cloud");
      if (onDone) onDone();
    } catch (err) {
      toast(err.message || "Không xóa được tài khoản");
    }
  });
}

function openSoraCloudModal() {
  $("#sora-cloud-modal")?.remove();
  const overlay = document.createElement("div");
  overlay.id = "sora-cloud-modal";
  overlay.className = "modal-backdrop";
  overlay.innerHTML = `<div class="modal-card" style="width:min(620px,92vw);padding:0;background:transparent;border:none;box-shadow:none">
    ${buildSoraCloudCardHtml()}
    <div style="text-align:right;margin-top:8px"><button class="secondary-btn" id="btn-close-cloud-modal">Đóng</button></div>
  </div>`;
  document.body.appendChild(overlay);
  const close = () => {
    if (appState._cloudPollTimer) {
      clearTimeout(appState._cloudPollTimer);
      appState._cloudPollTimer = null;
    }
    overlay.remove();
  };
  overlay.addEventListener("click", (e) => { if (e.target === overlay) close(); });
  overlay.querySelector("#btn-close-cloud-modal")?.addEventListener("click", close);
  wireSoraCloudControls(overlay, (kind) => {
    if (kind === "profile") {
      openSoraCloudModal();
      if (appState.view === "settings") renderSettingsView();
    } else {
      close();
      if (appState.view === "settings") renderSettingsView();
    }
  });
}

window.__onYTMAuthUpdated = (isAuth) => {
  appState.authenticated = !!isAuth;
  appState.homeSections = null;
  updateAccountUI();
  toast(isAuth ? "Đã đăng nhập YouTube Music thành công!" : "Đã cập nhật trạng thái tài khoản");
  if (["settings", "home", "playlists", "liked", "albums", "artists"].includes(appState.view)) {
    renderCurrentView();
  }
};

function openYouTubeLogin(switchAccount = false) {
  if (window.pywebview?.api?.open_ytmusic_login) {
    toast("Đang mở cửa sổ đăng nhập YouTube Music...");
    window.pywebview.api.open_ytmusic_login(switchAccount);
  } else {
    toast("Vui lòng mở bằng app Desktop để dùng cửa sổ đăng nhập");
  }
}

/* --- SETTINGS VIEW --- */
function renderThemeStudioContent() {
  const host = $("#theme-studio-body");
  if (!host) return;
  const cat = appState.themeCategory || "all";
  const animeData = appState.animeThemesData;
  const animeTotal = animeData?.items?.length || 0;

  if (cat === "anime") {
    if (!animeData) {
      host.innerHTML = `<div class="empty-state" style="padding:28px 12px">Đang tải bộ sưu tập Anime / Japanese (800+ artwork từ Drive)...</div>`;
      loadAnimeThemesManifest().then((loaded) => {
        if (loaded && appState.view === "settings" && appState.themeCategory === "anime") {
          renderSettingsView();
        }
      });
      return;
    }

    const filtered = getFilteredAnimeItems();
    const visible = filtered.slice(0, appState.animeVisibleCount);
    const curBlur = appState.themeCustom?.blur ?? 6;
    const curDim = appState.themeCustom?.dim ?? 58;
    const hasCustom = !!appState.themeCustom?.customPath;

    host.innerHTML = `
      <div class="anime-controls-bar">
        <select class="anime-select" id="anime-folder-select" title="Lọc theo thư mục cuộc thi">
          <option value="all" ${appState.animeFolderFilter === "all" ? "selected" : ""}>Tất cả chủ đề (${animeTotal})</option>
          ${(animeData.collections || []).map((c) => `
            <option value="${esc(c.id)}" ${appState.animeFolderFilter === c.id ? "selected" : ""}>${esc(c.name)} (${c.count})</option>
          `).join("")}
        </select>
        <input class="anime-search-inp" id="anime-search-input" type="search" value="${esc(appState.animeSearchQuery)}" placeholder="Tìm tên artwork..." />
        <label class="anime-slider-group">
          <span>Mờ nền <strong id="lbl-wp-blur">${curBlur}px</strong></span>
          <input type="range" id="range-wp-blur" min="0" max="22" step="1" value="${curBlur}" />
        </label>
        <label class="anime-slider-group">
          <span>Độ dịu <strong id="lbl-wp-dim">${curDim}%</strong></span>
          <input type="range" id="range-wp-dim" min="25" max="88" step="1" value="${curDim}" />
        </label>
        <span class="setting-desc" style="margin-left:auto">${filtered.length} artwork • màu tự thích ứng</span>
      </div>
      <div class="theme-gallery">
        ${hasCustom ? `
          <button class="theme-card ${appState.theme === "anime:custom" ? "active" : ""}" data-theme-id="anime:custom">
            <div class="theme-preview-box">
              <img loading="lazy" decoding="async" src="/api/themes/custom-wallpaper?path=${encodeURIComponent(appState.themeCustom.customPath)}" alt="Custom Wallpaper" style="position:absolute;inset:0;width:100%;height:100%;object-fit:cover" />
              <div class="anime-swatch-row" style="position:relative;z-index:2">
                <span class="anime-swatch-dot" style="background:${appState.themeCustom.accent}"></span>
                <span class="anime-swatch-dot" style="background:${appState.themeCustom.accent2}"></span>
                <span class="anime-swatch-dot" style="background:${appState.themeCustom.bgTint}"></span>
              </div>
            </div>
            <div class="theme-card-title">Ảnh của bạn</div>
            <div class="theme-card-desc">Ảnh nền riêng &amp; phối màu tự trích xuất</div>
          </button>
        ` : ""}
        ${visible.map((item) => `
          <button class="theme-card ${appState.theme === "anime:" + item.id ? "active" : ""}" data-theme-id="anime:${esc(item.id)}">
            <div class="theme-preview-box" style="background:${item.bgTint}">
              <img loading="lazy" decoding="async" src="/api/themes/wallpaper/${esc(item.id)}?sz=400" alt="${esc(item.name)}" onerror="this.style.display='none'" style="position:absolute;inset:0;width:100%;height:100%;object-fit:cover" />
              <div class="anime-swatch-row" style="position:relative;z-index:2" title="Bảng màu tự động: ${esc(item.accent)} / ${esc(item.accent2)}">
                <span class="anime-swatch-dot" style="background:${item.accent}"></span>
                <span class="anime-swatch-dot" style="background:${item.accent2}"></span>
                <span class="anime-swatch-dot" style="background:${item.bgTint}"></span>
              </div>
            </div>
            <div class="theme-card-title" title="${esc(item.name)}">${esc(item.name)}</div>
            <div class="theme-card-desc">${esc(item.colName)}</div>
          </button>
        `).join("")}
      </div>
      ${visible.length < filtered.length ? `
        <div style="display:flex;justify-content:center;margin-top:8px">
          <button class="secondary-btn" id="btn-anime-load-more">Xem thêm (${visible.length}/${filtered.length})</button>
        </div>
      ` : ""}
    `;

    host.querySelector("#anime-folder-select")?.addEventListener("change", (e) => {
      appState.animeFolderFilter = e.target.value;
      appState.animeVisibleCount = 24;
      renderThemeStudioContent();
    });
    let animeSearchDebounce = null;
    host.querySelector("#anime-search-input")?.addEventListener("input", (e) => {
      appState.animeSearchQuery = e.target.value;
      appState.animeVisibleCount = 24;
      clearTimeout(animeSearchDebounce);
      animeSearchDebounce = setTimeout(() => {
        renderThemeStudioContent();
        const inp = $("#anime-search-input");
        if (inp) { inp.focus(); inp.setSelectionRange(inp.value.length, inp.value.length); }
      }, 150);
    });
    host.querySelector("#range-wp-blur")?.addEventListener("input", (e) => {
      appState.themeCustom = { ...appState.themeCustom, blur: Number(e.target.value) };
      const lb = $("#lbl-wp-blur");
      if (lb) lb.textContent = `${e.target.value}px`;
      applyWallpaperVars();
    });
    host.querySelector("#range-wp-blur")?.addEventListener("change", () => scheduleSaveState());
    host.querySelector("#range-wp-dim")?.addEventListener("input", (e) => {
      appState.themeCustom = { ...appState.themeCustom, dim: Number(e.target.value) };
      const lb = $("#lbl-wp-dim");
      if (lb) lb.textContent = `${e.target.value}%`;
      applyWallpaperVars();
    });
    host.querySelector("#range-wp-dim")?.addEventListener("change", () => scheduleSaveState());
    host.querySelector("#btn-anime-load-more")?.addEventListener("click", () => {
      appState.animeVisibleCount += 24;
      renderThemeStudioContent();
    });
    host.querySelectorAll(".theme-card[data-theme-id]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const tid = btn.dataset.themeId;
        applyTheme(tid, true);
        if (tid === "anime:custom") toast("Đã bật ảnh nền riêng với màu thích ứng");
        else {
          const hit = (appState.animeThemesData?.items || []).find((x) => `anime:${x.id}` === tid);
          if (hit) toast(`Anime: ${hit.name} (${hit.colName})`);
        }
      });
    });
    return;
  }

  const list = getThemesForCategory(cat);
  host.innerHTML = `
    <div class="theme-gallery">
      ${list.map((t) => `
        <button class="theme-card ${appState.theme === t.id ? "active" : ""}" data-theme-id="${t.id}">
          <div class="theme-preview-box" style="background:${t.swatch}">
            <div class="theme-preview-pill"></div>
            <div class="theme-preview-dot" style="background:${t.dot}"></div>
          </div>
          <div class="theme-card-title">${esc(t.name)}</div>
          <div class="theme-card-desc">${esc(t.desc)}</div>
        </button>
      `).join("")}
    </div>
  `;
  host.querySelectorAll(".theme-card[data-theme-id]").forEach((btn) => {
    btn.addEventListener("click", () => {
      applyTheme(btn.dataset.themeId, true);
      const found = THEMES.find((x) => x.id === btn.dataset.themeId);
      if (found) toast(`Đã chuyển giao diện: ${found.name}`);
    });
  });
}

function renderSettingsView() {
  const stage = $("#main-stage");
  const animeCount = appState.animeThemesData?.items?.length || 0;
  stage.innerHTML = `
    <div class="view-header">
      <div>
        <h1 class="view-title">Settings</h1>
        <p class="view-subtitle">Giao diện (Multi-Theme &amp; Anime), tài khoản YouTube Music, engine &amp; cache</p>
      </div>
    </div>
    <div class="settings-grid">
      ${buildSoraCloudCardHtml()}
      <div class="setting-panel theme-studio-panel">
        <div class="theme-studio-head">
          <div>
            <h3>Giao diện &amp; Chất liệu UI (Multi-Theme Studio)</h3>
            <div class="setting-desc">Chọn phong cách dịu mắt hoặc Anime/Japanese tự đổi màu theo ảnh nền (Mặc định: Obsidian Dark)</div>
          </div>
          <div class="theme-studio-actions">
            <button class="secondary-btn" id="btn-theme-random">Ngẫu nhiên</button>
            <button class="secondary-btn" id="btn-pick-custom-wp">Ảnh từ máy</button>
          </div>
        </div>
        <div class="theme-cat-tabs">
          ${THEME_CATEGORIES.map((c) => {
            const label = c.id === "anime" && animeCount ? `Anime / Japanese (${animeCount})` : c.label;
            return `<button class="theme-cat-btn ${appState.themeCategory === c.id ? "active" : ""}" data-theme-cat="${c.id}">${label}</button>`;
          }).join("")}
        </div>
        <div id="theme-studio-body"></div>
      </div>

      <div class="setting-panel">
        <h3>Tài khoản YouTube Music</h3>
        <div class="setting-row">
          <div>
            <div><strong>${appState.authenticated ? "Đã đăng nhập YouTube Music" : "Chưa đăng nhập"}</strong></div>
            <div class="setting-desc">${appState.authenticated ? "Đang đồng bộ Home, Playlists, Liked Songs & Albums của bạn" : "Đăng nhập để đồng bộ Playlist, Liked Songs và gợi ý cá nhân"}</div>
          </div>
        </div>
        <div style="display:flex;gap:8px;flex-wrap:wrap">
          <button class="primary-btn" id="btn-ytm-login">${appState.authenticated ? "Đổi tài khoản YouTube" : "Đăng nhập YouTube Music"}</button>
          ${appState.authenticated ? `<button class="danger-btn" id="btn-ytm-logout">Đăng xuất</button>` : ""}
        </div>
        <details style="margin-top:4px">
          <summary class="setting-desc" style="cursor:pointer">Hoặc dán Cookie YouTube Music thủ công</summary>
          <div style="display:flex;flex-direction:column;gap:8px;margin-top:8px">
            <textarea id="manual-cookie-input" class="cookie-input-area" placeholder="Dán chuỗi Cookie từ music.youtube.com (có SAPISID / __Secure-1PSID)..."></textarea>
            <div><button class="secondary-btn" id="btn-save-cookie">Lưu Cookie</button></div>
          </div>
        </details>
      </div>

      <div class="setting-panel">
        <h3>Audio Pro, Crossfade &amp; Visualizer</h3>
        <div class="setting-row">
          <div>
            <div><strong>Audio Studio (10-Band EQ, Crossfade, Reverb)</strong></div>
            <div class="setting-desc">Crossfade ${appState.audioDsp.crossfadeSec || 0}s • Preset ${esc((window.EQ_PRESETS?.[appState.audioDsp.eqPreset]?.name) || "Flat")} • Normalize ${appState.audioDsp.normalize ? "Bật" : "Tắt"} • ${Number(appState.audioDsp.speed || 1).toFixed(2)}x</div>
          </div>
          <button class="primary-btn" id="btn-open-dsp-settings">Mở Audio Studio</button>
        </div>
        <div class="setting-row">
          <div>
            <div><strong>Audio Visualizer theo nhịp bass</strong></div>
            <div class="setting-desc">Quầng sáng &amp; thanh sóng mảnh theo nhịp nhạc ở màn hình Now Playing</div>
          </div>
          <div class="segmented">
            ${[["both", "Cả hai"], ["glow", "Quầng sáng"], ["bars", "Sóng"], ["off", "Tắt"]].map(([k, lbl]) =>
              `<button class="seg-btn ${appState.audioDsp.visualizer === k ? "active" : ""}" data-viz="${k}">${lbl}</button>`
            ).join("")}
          </div>
        </div>
        <div class="setting-row">
          <div>
            <div><strong>Endless Playback (Auto-Radio)</strong></div>
            <div class="setting-desc">Tự động thêm bài liên quan khi sắp hết hàng đợi</div>
          </div>
          <label class="switch"><input id="set-endless" type="checkbox" ${appState.endlessPlayback ? "checked" : ""} /><span class="switch-slider"></span></label>
        </div>
        <div class="setting-row">
          <div>
            <div><strong>Số bài tải trước (Prefetch Ahead)</strong></div>
            <div class="setting-desc">Tải sẵn vào ổ đĩa &amp; nạp trước Deck 2 để chuyển bài 0 giây</div>
          </div>
          <div class="segmented">
            ${[1, 2, 3].map((n) => `<button class="seg-btn ${appState.prefetchCount === n ? "active" : ""}" data-pf="${n}">${n} bài</button>`).join("")}
          </div>
        </div>
      </div>

      <div class="setting-panel">
        <h3>Desktop Windows, Offline &amp; Discord RPC</h3>
        <div class="setting-row">
          <div>
            <div><strong>Chạy ngầm ở khay hệ thống (System Tray)</strong></div>
            <div class="setting-desc">Bấm X luôn thoát hẳn ứng dụng; dùng nút này hoặc nút thu gọn trên thanh trên / Mini-Player để ẩn xuống khay</div>
          </div>
          <button class="secondary-btn" id="btn-settings-tray">Thu xuống khay</button>
        </div>
        <div class="setting-row">
          <div>
            <div><strong>Chế độ Offline thông minh</strong></div>
            <div class="setting-desc">Ưu tiên phát nhạc đã cache / đã tải, tự bỏ qua bài cần mạng</div>
          </div>
          <label class="switch"><input id="set-offline-mode" type="checkbox" ${appState.desktop.offlineMode ? "checked" : ""} /><span class="switch-slider"></span></label>
        </div>
        <div class="setting-row">
          <div>
            <div><strong>Discord Rich Presence</strong> <span class="badge-mini ${appState.discordStatus?.connected ? "ready" : "idle"}" id="discord-status-badge">${appState.discordStatus?.connected ? "Đã kết nối" : "Chưa kết nối"}</span></div>
            <div class="setting-desc">Hiển thị bài đang nghe + thanh thời gian trực tiếp trên Discord Desktop (IPC thuần)</div>
            <div class="setting-desc" id="discord-error-desc" style="color:#fca5a5;margin-top:3px;display:${appState.discordStatus?.error && !appState.discordStatus?.connected ? "block" : "none"}">${esc(appState.discordStatus?.error || "")}${String(appState.discordStatus?.error || "").includes("Client ID") ? " — Hãy tạo App miễn phí tại discord.com/developers/applications và dán Application ID bên dưới." : ""}</div>
          </div>
          <div style="display:flex;gap:8px;align-items:center">
            <button class="secondary-btn" id="btn-test-discord" style="padding:5px 10px;font-size:12px">Kiểm tra</button>
            <label class="switch"><input id="set-discord-rpc" type="checkbox" ${appState.desktop.discordRpc !== false ? "checked" : ""} /><span class="switch-slider"></span></label>
          </div>
        </div>
        <details style="margin-top:2px">
          <summary class="setting-desc" style="cursor:pointer">Tùy chỉnh Discord Application ID (không bắt buộc)</summary>
          <div style="display:flex;gap:8px;margin-top:8px">
            <input id="inp-discord-appid" class="modal-input" style="flex:1;height:34px" value="${esc(appState.desktop.discordClientId || "")}" placeholder="Mặc định Sora (để trống nếu không đổi)" />
            <button class="secondary-btn" id="btn-save-discord-id" style="padding:6px 12px">Lưu</button>
          </div>
        </details>
      </div>

      <div class="setting-panel">
        <h3>Phát trên điện thoại</h3>
        <div class="setting-desc" id="mobile-playback-status">Kết nối Sora Mobile khi hai thiết bị cùng Wi-Fi.</div>
        <div class="setting-row">
          <label for="mobile-playback-edit" style="cursor:pointer">Cho phép sửa playlist cục bộ từ điện thoại</label>
          <label class="switch"><input id="mobile-playback-edit" type="checkbox" /><span class="switch-slider"></span></label>
        </div>
        <div class="setting-row">
          <label for="mobile-playback-rate" style="cursor:pointer">Cho phép thích hoặc bỏ thích bài hát từ điện thoại</label>
          <label class="switch"><input id="mobile-playback-rate" type="checkbox" /><span class="switch-slider"></span></label>
        </div>
        <div class="setting-row">
          <input id="mobile-playback-address" class="modal-input" readonly hidden aria-label="Địa chỉ kết nối Sora Mobile" style="min-width:0;flex:1">
          <button class="secondary-btn" id="mobile-playback-copy" hidden>Sao chép</button>
          <button class="primary-btn" id="mobile-playback-toggle">Bật kết nối</button>
        </div>
      </div>

      <div class="setting-panel">
        <h3>Audio Prefetch Cache & Cập nhật</h3>
        <div class="setting-row">
          <div>
            <div><strong>Dung lượng Cache hiện tại</strong></div>
            <div class="setting-desc" id="cache-stats-desc">${appState.cache.count} bài • ${appState.cache.sizeMb} MB / ${appState.cache.maxMb} MB</div>
          </div>
          <button class="secondary-btn" id="btn-clear-cache">Xóa Cache</button>
        </div>
        <div class="setting-row">
          <div>
            <div><strong>Phiên bản v${esc(appState.appVersion)}</strong></div>
            <div class="setting-desc" id="update-status-desc">${
              appState.updateInfo?.hasUpdate
                ? `Đã có bản mới v${esc(appState.updateInfo.remoteVersion)}: ${esc(appState.updateInfo.changelog || "")}`
                : appState.updateInfo?.ok
                ? "Đang dùng phiên bản mới nhất • Tự kiểm tra liên tục khi app mở"
                : "Tự kiểm tra ngầm từ GitHub • Cập nhật không gián đoạn nhạc"
            }</div>
          </div>
          <div style="display:flex;gap:8px;flex-shrink:0">
            <button class="secondary-btn" id="btn-check-update">Kiểm tra</button>
            ${appState.updateInfo?.hasUpdate ? `<button class="primary-btn" id="btn-apply-update">${appState.updatingNow ? "Đang cập nhật..." : "Cập nhật ngay"}</button>` : ""}
          </div>
        </div>
      </div>

      <div class="setting-panel">
        <h3>Phím tắt nhanh</h3>
        <div class="setting-desc" style="display:grid;grid-template-columns:1fr 1fr;gap:8px;font-family:var(--font-mono);font-size:12px">
          <span>Space : Play / Pause</span>
          <span>Ctrl + → : Bài tiếp</span>
          <span>Ctrl + ← : Bài trước</span>
          <span>← / → : Tua ±5s</span>
          <span>L : Now Playing / Lyrics</span>
          <span>Q : Mở Hàng đợi</span>
          <span>Ctrl + M : Mini-Player</span>
          <span>Ctrl + K : Tìm kiếm</span>
          <span>F11 : Toàn màn hình</span>
        </div>
      </div>
    </div>`;

  renderThemeStudioContent();
  if (!appState.animeThemesData) {
    loadAnimeThemesManifest().then((loaded) => {
      if (loaded && appState.view === "settings") {
        const animeTab = $('.theme-cat-btn[data-theme-cat="anime"]');
        if (animeTab) animeTab.textContent = `Anime / Japanese (${loaded.items?.length || 0})`;
      }
    });
  }

  $$(".theme-cat-btn[data-theme-cat]").forEach((btn) => {
    btn.addEventListener("click", () => {
      appState.themeCategory = btn.dataset.themeCat;
      $$(".theme-cat-btn[data-theme-cat]").forEach((b) => b.classList.toggle("active", b === btn));
      renderThemeStudioContent();
    });
  });

  const mobileAddress = $("#mobile-playback-address");
  const mobileToggle = $("#mobile-playback-toggle");
  const mobileCopy = $("#mobile-playback-copy");
  const mobileStatus = $("#mobile-playback-status");
  const mobileEdit = $("#mobile-playback-edit");
  const mobileRate = $("#mobile-playback-rate");
  if (mobileAddress && mobileToggle && mobileCopy && mobileStatus && mobileEdit && mobileRate) {
    const desktop = window.pywebview?.api;
    const updateMobilePlayback = ({ address, error, playlist_editing, rating_editing }) => {
      mobileAddress.hidden = !address;
      mobileAddress.value = address || "";
      mobileCopy.hidden = !address;
      mobileEdit.disabled = Boolean(address);
      mobileRate.disabled = Boolean(address);
      if (typeof playlist_editing === "boolean") mobileEdit.checked = playlist_editing;
      if (typeof rating_editing === "boolean") mobileRate.checked = rating_editing;
      mobileToggle.textContent = address ? "Tắt kết nối" : "Bật kết nối";
      mobileStatus.textContent = error || (address
        ? "Mở Settings trên điện thoại và dán địa chỉ vào mục Máy chủ Sora PC."
        : "Kết nối Sora Mobile khi hai thiết bị cùng Wi-Fi.");
    };
    if (desktop?.mobile_playback_status) {
      desktop.mobile_playback_status().then(updateMobilePlayback).catch(() => {
        updateMobilePlayback({ error: "Chưa kiểm tra được kết nối điện thoại." });
      });
    }
    mobileToggle.addEventListener("click", async () => {
      if (!desktop?.start_mobile_playback) {
        updateMobilePlayback({ error: "Mở Settings trong ứng dụng Sora PC để bật." });
        return;
      }
      mobileToggle.disabled = true;
      try {
        if (mobileAddress.value) {
          await desktop.stop_mobile_playback();
          updateMobilePlayback({});
        } else {
          updateMobilePlayback(await desktop.start_mobile_playback(mobileEdit.checked, mobileRate.checked));
        }
      } catch {
        updateMobilePlayback({ address: mobileAddress.value, error: "Chưa thay đổi được kết nối điện thoại." });
      } finally {
        mobileToggle.disabled = false;
      }
    });
    mobileCopy.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(mobileAddress.value);
        toast("Đã sao chép địa chỉ Sora");
      } catch {
        mobileAddress.focus();
        mobileAddress.select();
      }
    });
  }

  $("#btn-theme-random")?.addEventListener("click", async () => {
    await pickRandomTheme(appState.themeCategory === "anime");
    if (appState.view === "settings" && appState.themeCategory === "anime") renderThemeStudioContent();
  });

  $("#btn-pick-custom-wp")?.addEventListener("click", async () => {
    if (!window.pywebview?.api?.pick_wallpaper_file) {
      toast("Tính năng chọn file trực tiếp hoạt động trên app Desktop");
      return;
    }
    try {
      const picked = await window.pywebview.api.pick_wallpaper_file();
      if (!picked) return;
      toast("Đang trích xuất bảng màu từ ảnh...");
      const previewUrl = `/api/themes/custom-wallpaper?path=${encodeURIComponent(picked)}&t=${Date.now()}`;
      const palette = await extractImagePalette(previewUrl);
      appState.themeCustom = {
        ...appState.themeCustom,
        customPath: picked,
        ...(palette || {}),
      };
      appState.themeCategory = "anime";
      $$(".theme-cat-btn[data-theme-cat]").forEach((b) => b.classList.toggle("active", b.dataset.themeCat === "anime"));
      applyTheme("anime:custom", true);
      renderThemeStudioContent();
      toast("Đã áp dụng ảnh nền & phối màu tự động!");
    } catch {
      toast("Không đọc được file ảnh này");
    }
  });

  $("#btn-ytm-login")?.addEventListener("click", () => openYouTubeLogin(appState.authenticated));
  $("#btn-ytm-logout")?.addEventListener("click", async () => {
    await api("/api/auth/logout", { method: "POST" });
    appState.authenticated = false;
    appState.homeSections = null;
    updateAccountUI();
    toast("Đã đăng xuất YouTube Music");
    renderSettingsView();
  });
  $("#btn-save-cookie")?.addEventListener("click", async () => {
    const val = ($("#manual-cookie-input")?.value || "").trim();
    if (!val) { toast("Chưa nhập chuỗi Cookie"); return; }
    try {
      const res = await api("/api/auth/cookies", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ cookies: val }),
      });
      appState.authenticated = !!res.authenticated;
      appState.homeSections = null;
      updateAccountUI();
      toast(res.authenticated ? "Đã lưu Cookie & đăng nhập thành công!" : "Cookie không hợp lệ");
      renderSettingsView();
    } catch {
      toast("Lưu Cookie thất bại");
    }
  });

  $("#btn-open-dsp-settings")?.addEventListener("click", () => window.__openDspModal?.());
  $$(".seg-btn[data-viz]").forEach((btn) => {
    btn.addEventListener("click", () => {
      player.applyDspConfig({ visualizer: btn.dataset.viz });
      $$(".seg-btn[data-viz]").forEach((b) => b.classList.toggle("active", b === btn));
      scheduleSaveState();
    });
  });
  $("#btn-settings-tray")?.addEventListener("click", () => {
    if (window.pywebview?.api?.hide_to_tray) window.pywebview.api.hide_to_tray();
    else toast("Tính năng khay hệ thống hoạt động trên app Desktop");
  });
  $("#set-offline-mode")?.addEventListener("change", (e) => {
    window.__setOfflineMode?.(e.target.checked);
  });
  $("#set-discord-rpc")?.addEventListener("change", async (e) => {
    appState.desktop.discordRpc = e.target.checked;
    scheduleSaveState();
    try {
      const r = await api("/api/discord/config", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ enabled: e.target.checked }),
      });
      appState.discordStatus = r.status || appState.discordStatus;
      const bd = $("#discord-status-badge");
      if (bd) {
        bd.textContent = appState.discordStatus.connected ? "Đã kết nối" : "Chưa kết nối";
        bd.className = `badge-mini ${appState.discordStatus.connected ? "ready" : "idle"}`;
      }
      if (e.target.checked) window.__syncDiscordPresence?.();
    } catch {}
  });
  wireSoraCloudControls(stage, () => renderSettingsView());
  $("#btn-test-discord")?.addEventListener("click", async (e) => {
    const btn = e.currentTarget;
    btn.disabled = true;
    btn.textContent = "Đang thử…";
    try {
      const r = await api("/api/discord/test", { method: "POST" });
      const st = r.status || {};
      appState.discordStatus = st;
      const bd = $("#discord-status-badge");
      if (bd) {
        bd.textContent = st.connected ? "Đã kết nối" : (st.enabled ? "Chưa kết nối" : "Đang tắt");
        bd.className = `badge-mini ${st.connected ? "ready" : "idle"}`;
      }
      const errEl = $("#discord-error-desc");
      if (errEl) {
        const msg = st.error || "";
        errEl.style.display = !st.connected && msg ? "block" : "none";
        errEl.textContent = msg + (msg.includes("Client ID") ? " — Hãy tạo App miễn phí tại discord.com/developers/applications và dán Application ID bên dưới." : "");
      }
      toast(st.connected ? "Đã kết nối Discord Rich Presence!" : (st.error || "Không kết nối được Discord"));
    } catch {
      toast("Không kiểm tra được Discord RPC");
    } finally {
      btn.disabled = false;
      btn.textContent = "Kiểm tra";
    }
  });
  $("#btn-save-discord-id")?.addEventListener("click", async () => {
    const cid = ($("#inp-discord-appid")?.value || "").trim();
    appState.desktop.discordClientId = cid;
    scheduleSaveState();
    try {
      const r = await api("/api/discord/config", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ clientId: cid }),
      });
      appState.discordStatus = r.status || appState.discordStatus;
      toast("Đã cập nhật Discord Application ID");
    } catch {}
  });
  api("/api/discord/status").then((st) => {
    appState.discordStatus = st;
    const bd = $("#discord-status-badge");
    if (bd) {
      bd.textContent = st.connected ? "Đã kết nối" : (st.enabled ? "Discord chưa mở" : "Đang tắt");
      bd.className = `badge-mini ${st.connected ? "ready" : "idle"}`;
    }
  }).catch(() => {});

  $("#set-endless").addEventListener("change", (e) => {
    appState.endlessPlayback = e.target.checked;
    updateTransportUI();
    scheduleSaveState();
  });
  $$(".seg-btn[data-pf]").forEach((btn) => {
    btn.addEventListener("click", () => {
      appState.prefetchCount = Number(btn.dataset.pf);
      $$(".seg-btn[data-pf]").forEach((b) => b.classList.toggle("active", b === btn));
      player.triggerUpcomingPrefetch();
      scheduleSaveState();
    });
  });
  $("#btn-clear-cache").addEventListener("click", async () => {
    const res = await api("/api/cache/clear", { method: "POST" });
    appState.cache = res.cache;
    appState.prefetchStatuses = {};
    toast(`Đã dọn ${res.removed} tệp cache`);
    renderSettingsView();
  });

  $("#btn-check-update")?.addEventListener("click", async () => {
    const desc = $("#update-status-desc");
    if (desc) desc.textContent = "Đang kiểm tra bản cập nhật trên GitHub...";
    try {
      const info = await api("/api/update/check");
      appState.updateInfo = info;
      updateUpdatePill();
      if (info.hasUpdate) {
        toast(`Có bản mới v${info.remoteVersion}!`);
      } else if (info.ok) {
        toast(`Đang ở bản mới nhất (v${info.localVersion})`);
      } else {
        toast(info.error || "Chưa kiểm tra được bản cập nhật");
      }
      renderSettingsView();
    } catch {
      if (desc) desc.textContent = "Lỗi kết nối GitHub";
    }
  });

  $("#btn-apply-update")?.addEventListener("click", () => applySeamlessUpdate());
}

function hotReloadStylesheet() {
  const oldLink = document.querySelector('link[rel="stylesheet"][href*="/static/styles.css"]');
  if (!oldLink) return;
  const fresh = document.createElement("link");
  fresh.rel = "stylesheet";
  fresh.href = `/static/styles.css?t=${Date.now()}`;
  fresh.onload = () => {
    try { oldLink.remove(); } catch {}
  };
  oldLink.after(fresh);
}

async function applySeamlessUpdate() {
  if (appState.updatingNow) return;
  appState.updatingNow = true;
  const pill = $("#update-pill");
  const pillSpan = pill?.querySelector("span");
  const btn = $("#btn-apply-update");
  if (pillSpan) pillSpan.textContent = "Đang cập nhật...";
  if (btn) { btn.disabled = true; btn.textContent = "Đang tải..."; }
  toast("Đang cập nhật ngầm — nhạc vẫn phát bình thường...");

  try {
    const res = await api("/api/update/apply", { method: "POST" });
    if (res.ok && res.restarting) {
      if (pillSpan) pillSpan.textContent = "Đang cài đặt lại...";
      if (btn) btn.textContent = "Đang cài đặt...";
      toast(`Đã tải v${res.updatedTo || ""} — Sora đang cài đặt và tự mở lại (~3 giây)...`, 5000);
    } else if (res.ok) {
      appState.appVersion = res.updatedTo || appState.appVersion;
      appState.updateInfo = {
        ok: true,
        localVersion: appState.appVersion,
        remoteVersion: appState.appVersion,
        hasUpdate: false,
      };
      hotReloadStylesheet();
      updateUpdatePill();
      if (appState.view === "settings") renderSettingsView();
      toast(`Đã cập nhật lên v${appState.appVersion} (không gián đoạn trải nghiệm!)`, 3600);
    } else {
      toast(`Cập nhật lỗi: ${res.error || "Unknown"}`);
      updateUpdatePill();
      if (btn) { btn.disabled = false; btn.textContent = "Cập nhật ngay"; }
    }
  } catch {
    toast("Tải bản cập nhật thất bại");
    updateUpdatePill();
    if (btn) { btn.disabled = false; btn.textContent = "Cập nhật ngay"; }
  } finally {
    appState.updatingNow = false;
  }
}

async function checkUpdatesSilently(force = false) {
  const now = Date.now();
  if (!force && now - appState.lastUpdateCheckAt < 45000) return;
  appState.lastUpdateCheckAt = now;
  try {
    const h = await api("/api/health");
    if (h.version) appState.appVersion = h.version;
    const u = await api("/api/update/check");
    const prevHadUpdate = !!appState.updateInfo?.hasUpdate;
    const prevRemote = appState.updateInfo?.remoteVersion;
    appState.updateInfo = u;
    updateUpdatePill();
    if (u.hasUpdate && (!prevHadUpdate || prevRemote !== u.remoteVersion)) {
      toast(`Có bản cập nhật mới v${u.remoteVersion} — bấm nút Cập nhật góc trên để cài đặt`, 4000);
    }
    if (appState.view === "settings") renderSettingsView();
  } catch {}
}

function updateUpdatePill() {
  const pill = $("#update-pill");
  if (!pill) return;
  if (appState.updateInfo?.hasUpdate) {
    pill.style.display = "inline-flex";
    pill.querySelector("span").textContent = `Cập nhật v${appState.updateInfo.remoteVersion}`;
    pill.title = `Bấm để cập nhật ngay lên v${appState.updateInfo.remoteVersion} (không dừng nhạc, không reset app)`;
  } else {
    pill.style.display = "none";
  }
}

/* --- SHARED TRACK TABLE --- */
function renderTrackTable(container, tracks, opts = {}) {
  const curId = appState.queue[appState.currentIndex]?.id;
  const CHUNK = 60;
  let rendered = 0;

  container.innerHTML = `<div class="track-table"></div><div class="track-load-more-wrap"></div>`;
  const tableEl = container.querySelector(".track-table");
  const sentinelWrap = container.querySelector(".track-load-more-wrap");
  let observer = null;

  const wireRow = (row, idx) => {
    const tr = tracks[idx];
    attachHoverPrewarm(row, tr.id);
    row.addEventListener("contextmenu", (e) => {
      window.__openTrackContextMenu?.(e, tr, { playlistId: opts.playlistId || null });
    });
    row.addEventListener("click", (e) => {
      if (e.target.closest(".btn-tr-next")) {
        e.stopPropagation();
        addTrackToQueue(tr, true);
        return;
      }
      if (e.target.closest(".btn-tr-dl")) {
        e.stopPropagation();
        triggerDownload(tr);
        return;
      }
      if (opts.hybridRadio) {
        playSearchTrackHybrid(tr);
      } else {
        playTracksList(tracks, idx);
      }
    });
  };

  const appendChunk = () => {
    const end = tracks.length > 80 ? Math.min(tracks.length, rendered + CHUNK) : tracks.length;
    if (end <= rendered) return;
    const frag = document.createDocumentFragment();
    for (let i = rendered; i < end; i++) {
      const tr = tracks[i];
      const div = document.createElement("div");
      div.className = `track-row ${tr.id === curId ? "playing" : ""}`;
      div.dataset.tidx = String(i);
      div.dataset.tid = tr.id || "";
      div.innerHTML = `
        <div class="tr-idx">${i + 1}</div>
        <img class="tr-thumb" src="${esc(tr.thumbnail || ytFallbackThumb(tr))}" loading="lazy" alt="" onerror="if('${esc(ytFallbackThumb(tr))}' && this.src!=='${esc(ytFallbackThumb(tr))}') this.src='${esc(ytFallbackThumb(tr))}'; else this.style.visibility='hidden'" />
        <div class="tr-main">
          <div class="tr-title">${esc(tr.title)}</div>
          <div class="tr-artist">${esc(tr.artist)}</div>
        </div>
        <div class="tr-album">${esc(tr.album || "")}</div>
        <div class="tr-dur">${tr.duration ? fmtTime(tr.duration) : "--:--"}</div>
        <div class="tr-actions">
          <button class="icon-btn subtle btn-tr-next" title="Phát kế tiếp">
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>
          </button>
          <button class="icon-btn subtle btn-tr-dl" title="Tải về máy">
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>
          </button>
        </div>`;
      wireRow(div, i);
      frag.appendChild(div);
    }
    tableEl.appendChild(frag);
    rendered = end;

    if (rendered < tracks.length) {
      const rem = tracks.length - rendered;
      sentinelWrap.innerHTML = `<button class="secondary-btn btn-load-more-tracks" style="margin:12px auto;display:block">Tải thêm (còn ${rem} bài)</button>`;
      const btn = sentinelWrap.querySelector(".btn-load-more-tracks");
      btn?.addEventListener("click", appendChunk);
      if (observer) observer.disconnect();
      if ("IntersectionObserver" in window && btn) {
        observer = new IntersectionObserver((entries) => {
          if (entries.some((en) => en.isIntersecting)) appendChunk();
        }, { rootMargin: "240px" });
        observer.observe(btn);
      }
    } else {
      sentinelWrap.innerHTML = "";
      if (observer) { observer.disconnect(); observer = null; }
    }
  };

  appendChunk();
  // Pre-resolve stream URLs for top 4 visible tracks so clicking any top result skips yt-dlp delay!
  const topIds = tracks.slice(0, 4).map((t) => t.id);
  if (topIds.length) prewarmIds(topIds, "resolve");
}

function highlightPlayingRows() {
  const curId = appState.queue[appState.currentIndex]?.id;
  $$(".track-row").forEach((r) => r.classList.toggle("playing", r.dataset.tid === curId));
}

/* --- QUEUE DRAWER --- */
function renderQueueIfOpen() {
  const drawer = $("#queue-drawer");
  if (!drawer.classList.contains("open")) return;
  const list = $("#queue-list");
  $("#queue-count-label").textContent = `${appState.queue.length} tracks`;
  if (!appState.queue.length) {
    list.innerHTML = `<div class="empty-state">Hàng đợi đang trống</div>`;
    return;
  }

  const cur = appState.queue[appState.currentIndex];
  const upNext = appState.queue.slice(appState.currentIndex + 1, appState.currentIndex + 40);

  let html = `<div class="queue-label">Now Playing</div>`;
  if (cur) {
    html += `
      <div class="q-item current" data-qidx="${appState.currentIndex}">
        <img src="${esc(cur.thumbnail || "")}" alt="" />
        <div class="q-info">
          <div class="q-title">${esc(cur.title)}</div>
          <div class="q-sub"><span class="name">${esc(cur.artist)}</span></div>
        </div>
      </div>`;
  }

  if (upNext.length) {
    html += `<div class="queue-label">Up Next (${appState.queue.length - appState.currentIndex - 1}) • Kéo thả để sắp xếp</div>`;
    html += upNext.map((tr, off) => {
      const realIdx = appState.currentIndex + 1 + off;
      const st = tr.source === "local" ? "ready" : (appState.prefetchStatuses[tr.id] || "idle");
      const badge = off < 3
        ? `<span class="badge-mini ${st === "ready" ? "ready" : st === "caching" || st === "queued" ? "caching" : "idle"}">${st === "ready" ? "0ms" : st === "caching" || st === "queued" ? "..." : ""}</span>`
        : "";
      return `
        <div class="q-item" draggable="true" data-qidx="${realIdx}">
          <span class="q-drag-handle" title="Kéo thả để đổi thứ tự">⋮⋮</span>
          <img src="${esc(tr.thumbnail || "")}" loading="lazy" alt="" />
          <div class="q-info">
            <div class="q-title">${esc(tr.title)}</div>
            <div class="q-sub">${badge}<span class="name">${esc(tr.artist)}</span></div>
          </div>
          <button class="q-rm" data-rm="${realIdx}" title="Xóa khỏi hàng đợi"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg></button>
        </div>`;
    }).join("");
  }

  list.innerHTML = html;
  let dragFromIdx = -1;
  list.querySelectorAll(".q-item").forEach((el) => {
    const qIdx = Number(el.dataset.qidx);
    const tr = appState.queue[qIdx];
    el.addEventListener("contextmenu", (e) => {
      if (tr) window.__openTrackContextMenu?.(e, tr, { queueIndex: qIdx });
    });
    if (el.getAttribute("draggable") === "true") {
      el.addEventListener("dragstart", (e) => {
        dragFromIdx = qIdx;
        el.classList.add("dragging");
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("text/plain", String(qIdx));
      });
      el.addEventListener("dragend", () => {
        el.classList.remove("dragging");
        list.querySelectorAll(".q-item").forEach((x) => x.classList.remove("drag-over-top", "drag-over-bottom"));
        dragFromIdx = -1;
      });
      el.addEventListener("dragover", (e) => {
        if (dragFromIdx === -1 || dragFromIdx === qIdx) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "move";
        const rect = el.getBoundingClientRect();
        const isTop = e.clientY < rect.top + rect.height / 2;
        el.classList.toggle("drag-over-top", isTop);
        el.classList.toggle("drag-over-bottom", !isTop);
      });
      el.addEventListener("dragleave", () => {
        el.classList.remove("drag-over-top", "drag-over-bottom");
      });
      el.addEventListener("drop", (e) => {
        e.preventDefault();
        if (dragFromIdx === -1 || dragFromIdx === qIdx) return;
        const rect = el.getBoundingClientRect();
        const isTop = e.clientY < rect.top + rect.height / 2;
        const [moved] = appState.queue.splice(dragFromIdx, 1);
        let insertAt = qIdx > dragFromIdx ? qIdx - 1 : qIdx;
        if (!isTop) insertAt += 1;
        insertAt = Math.max(appState.currentIndex + 1, Math.min(appState.queue.length, insertAt));
        appState.queue.splice(insertAt, 0, moved);
        player.standbyTrackId = null;
        scheduleSaveState();
        renderQueueIfOpen();
        player.triggerUpcomingPrefetch();
      });
    }
    el.addEventListener("click", (e) => {
      const rmBtn = e.target.closest(".q-rm");
      if (rmBtn) {
        e.stopPropagation();
        const rIdx = Number(rmBtn.dataset.rm);
        appState.queue.splice(rIdx, 1);
        player.standbyTrackId = null;
        scheduleSaveState();
        renderQueueIfOpen();
        player.triggerUpcomingPrefetch();
        return;
      }
      player.consecutiveErrors = 0;
      player.loadAndPlay(qIdx, { autoplay: true });
    });
  });
}

async function triggerDownload(track) {
  if (!track || track.source === "local") return;
  toast(`Đang tải về (kèm tag & bìa): ${track.title}...`);
  try {
    const res = await api("/api/download", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        id: track.id,
        title: track.title,
        artist: track.artist,
        album: track.album || "",
        thumbnail: track.thumbnail || "",
      }),
    });
    toast(`Đã lưu kèm tag/cover: ${res.filename}`);
  } catch {
    toast(`Tải thất bại: ${track.title}`);
  }
}

/* ==========================================================================
   BIND CONTROLS & KEYBOARD SHORTCUTS
   ========================================================================== */
function bindEvents() {
  // Optional window controls if present (native Windows dark titlebar handles Min/Max/Close)
  $("#win-min")?.addEventListener("click", () => window.pywebview?.api?.minimize());
  $("#win-max")?.addEventListener("click", () => window.pywebview?.api?.toggle_maximize());
  $("#win-close")?.addEventListener("click", () => window.pywebview?.api?.close());

  $("#btn-sidebar-toggle").addEventListener("click", () => $("#sidebar").classList.toggle("collapsed"));
  $("#btn-nav-back").addEventListener("click", () => {
    if (appState.historyPos > 0) {
      appState.historyPos--;
      const h = appState.history[appState.historyPos];
      navigate(h.view, h.param, false);
    }
  });
  $("#btn-nav-fwd").addEventListener("click", () => {
    if (appState.historyPos < appState.history.length - 1) {
      appState.historyPos++;
      const h = appState.history[appState.historyPos];
      navigate(h.view, h.param, false);
    }
  });

  $("#topbar-search-trigger").addEventListener("click", () => navigate("search"));
  $("#update-pill")?.addEventListener("click", () => applySeamlessUpdate());
  $("#btn-theme-quick")?.addEventListener("click", (e) => {
    e.stopPropagation();
    const pop = $("#theme-popover");
    if (!pop) return;
    renderThemePopover();
    pop.style.display = pop.style.display === "none" ? "flex" : "none";
  });
  document.addEventListener("click", (e) => {
    const pop = $("#theme-popover");
    if (pop && pop.style.display !== "none" && !e.target.closest(".theme-picker-wrap")) {
      pop.style.display = "none";
    }
  });

  $$(".sidebar .nav-item").forEach((btn) => {
    btn.addEventListener("click", () => navigate(btn.dataset.view));
  });
  $("#sidebar-cloud-btn")?.addEventListener("click", () => {
    openSoraCloudModal();
  });
  $("#sidebar-ytm-btn")?.addEventListener("click", () => {
    if (appState.authenticated) navigate("settings");
    else openYouTubeLogin(false);
  });

  // Player controls
  $("#btn-play").addEventListener("click", () => player.togglePlay());
  $("#btn-next").addEventListener("click", () => player.next(true));
  $("#btn-prev").addEventListener("click", () => player.prev());
  $("#btn-shuffle").addEventListener("click", () => {
    appState.shuffle = !appState.shuffle;
    updateTransportUI();
    scheduleSaveState();
  });
  $("#btn-repeat").addEventListener("click", () => {
    appState.repeat = appState.repeat === "off" ? "all" : appState.repeat === "all" ? "one" : "off";
    updateTransportUI();
    scheduleSaveState();
  });
  $("#btn-endless").addEventListener("click", () => {
    appState.endlessPlayback = !appState.endlessPlayback;
    updateTransportUI();
    scheduleSaveState();
    toast(appState.endlessPlayback ? "Endless Radio: Bật" : "Endless Radio: Tắt");
  });

  $("#btn-like").addEventListener("click", async () => {
    const tr = appState.queue[appState.currentIndex];
    if (!tr || tr.source === "local") return;
    setTrackLiked(tr, !appState.likedIds.has(tr.id));
  });

  $("#btn-download").addEventListener("click", () => triggerDownload(appState.queue[appState.currentIndex]));
  $("#btn-lyrics-view").addEventListener("click", () => navigate(appState.view === "nowplaying" ? "home" : "nowplaying"));
  $("#mini-cover-wrap").addEventListener("click", () => navigate("nowplaying"));
  $("#mini-meta-trigger")?.addEventListener("click", () => navigate("nowplaying"));

  $("#btn-queue").addEventListener("click", () => {
    const d = $("#queue-drawer");
    d.classList.toggle("open");
    $("#btn-queue").classList.toggle("active", d.classList.contains("open"));
    renderQueueIfOpen();
  });
  $("#btn-close-queue").addEventListener("click", () => {
    $("#queue-drawer").classList.remove("open");
    $("#btn-queue").classList.remove("active");
  });
  $("#btn-reroll-radio")?.addEventListener("click", () => ensureEndlessRadio(true, { replaceUpcoming: true }));
  $("#btn-load-radio").addEventListener("click", () => ensureEndlessRadio(true));

  // Scrubber seeking (click + drag; only broadcast seek on mouseup so Jam isn't spammed)
  const trackEl = $("#progress-track");
  let draggingSeek = false;
  let lastDragSec = null;
  const seekAtEvent = (e, broadcast = true) => {
    const rect = trackEl.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    const dur = player.active.duration;
    if (isFinite(dur) && dur > 0) {
      lastDragSec = ratio * dur;
      if (broadcast) {
        player.seekTo(lastDragSec);
      } else {
        player.active.currentTime = Math.max(0, Math.min(dur - 0.05, lastDragSec));
        const fill = $("#progress-fill");
        if (fill) fill.style.width = `${ratio * 100}%`;
      }
    }
  };
  trackEl.addEventListener("mousedown", (e) => { draggingSeek = true; seekAtEvent(e, false); });
  window.addEventListener("mousemove", (e) => { if (draggingSeek) seekAtEvent(e, false); });
  window.addEventListener("mouseup", () => {
    if (draggingSeek && lastDragSec != null) player.seekTo(lastDragSec);
    draggingSeek = false;
    lastDragSec = null;
  });

  // Volume
  const volSlider = $("#volume-slider");
  volSlider.addEventListener("input", () => {
    appState.volume = Number(volSlider.value) / 100;
    appState.muted = appState.volume === 0;
    player.applyVolume();
    scheduleSaveState();
  });
  $("#btn-mute").addEventListener("click", () => {
    appState.muted = !appState.muted;
    volSlider.value = appState.muted ? 0 : Math.round(appState.volume * 100);
    player.applyVolume();
    scheduleSaveState();
  });

  // Global keyboard shortcuts
  window.addEventListener("keydown", (e) => {
    if (e.key === "F11") {
      e.preventDefault();
      window.pywebview?.api?.toggle_fullscreen();
      return;
    }
    const tag = document.activeElement?.tagName;
    if (e.ctrlKey && e.key.toLowerCase() === "k") {
      e.preventDefault();
      navigate("search");
      return;
    }
    if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || document.activeElement?.isContentEditable) return;
    if (e.key === "Escape") {
      window.__closeAllPopups?.();
      return;
    }
    if (e.ctrlKey && e.key.toLowerCase() === "m") {
      e.preventDefault();
      window.__toggleMiniPlayer?.();
      return;
    }
    if (e.code === "Space") { e.preventDefault(); player.togglePlay(); }
    else if (e.ctrlKey && e.key === "ArrowRight") { e.preventDefault(); player.next(true); }
    else if (e.ctrlKey && e.key === "ArrowLeft") { e.preventDefault(); player.prev(); }
    else if (e.key === "ArrowRight") { e.preventDefault(); player.seekTo((player.active.currentTime || 0) + 5); }
    else if (e.key === "ArrowLeft") { e.preventDefault(); player.seekTo((player.active.currentTime || 0) - 5); }
    else if (e.key.toLowerCase() === "m") { $("#btn-mute").click(); }
    else if (e.key.toLowerCase() === "q") { $("#btn-queue").click(); }
    else if (e.key.toLowerCase() === "l") { $("#btn-lyrics-view").click(); }
  });
}

/* ==========================================================================
   BOOT
   ========================================================================== */
async function boot() {
  bindEvents();
  try {
    const st = await api("/api/state");
    appState.queue = st.queue || [];
    appState.currentIndex = Math.min(Math.max(0, st.currentIndex || 0), Math.max(0, appState.queue.length - 1));
    appState.volume = (st.volume != null && st.volume > 0.02) ? st.volume : 0.85;
    appState.muted = !!st.muted;
    appState.shuffle = !!st.shuffle;
    appState.repeat = st.repeat || "off";
    appState.endlessPlayback = st.endlessPlayback ?? true;
    appState.prefetchCount = st.prefetchCount ?? 2;
    if (st.themeCustom && typeof st.themeCustom === "object") {
      appState.themeCustom = { ...appState.themeCustom, ...st.themeCustom };
    }
    if (st.audioDsp && typeof st.audioDsp === "object") {
      appState.audioDsp = { ...appState.audioDsp, ...st.audioDsp };
    }
    if (st.desktop && typeof st.desktop === "object") {
      appState.desktop = { ...appState.desktop, ...st.desktop };
    }
    appState.lyricsBilingual = st.lyricsBilingual || "off";
    appState.tasteGenres = Array.isArray(st.tasteGenres) ? st.tasteGenres : [];
    appState.tasteExplore = st.tasteExplore != null ? Math.max(0, Math.min(100, Number(st.tasteExplore))) : 35;
    appState.profileAvatar = String(st.profileAvatar || "");
    appState.recentTracks = Array.isArray(st.recentTracks) ? st.recentTracks : [];
    applyTheme(st.theme || "obsidian", false);
    if ((st.theme || "").startsWith("anime:")) {
      loadAnimeThemesManifest().catch(() => {});
    }
    appState.likedIds = new Set(st.likedIds || []);
    appState.authenticated = !!st.authenticated;
    appState.cache = st.cache || appState.cache;

    $("#volume-slider").value = appState.muted ? 0 : Math.round(appState.volume * 100);
    player.applyVolume();
    player.applyDspConfig(appState.audioDsp);
    window.__setOfflineMode?.(!!appState.desktop.offlineMode, false);
    updateTransportUI();
    updateAccountUI();

    if (appState.queue.length > 0) {
      const cur = appState.queue[appState.currentIndex];
      onTrackChanged(cur);
      // Pre-cache current + next 2 tracks immediately on startup so clicking Play & Auto-Next are instant!
      const bootPrefetch = [cur.id];
      if (appState.queue[appState.currentIndex + 1]) bootPrefetch.push(appState.queue[appState.currentIndex + 1].id);
      if (appState.queue[appState.currentIndex + 2]) bootPrefetch.push(appState.queue[appState.currentIndex + 2].id);
      fetch("/api/prefetch", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids: bootPrefetch }),
      }).catch(() => {});
      navigate("nowplaying");
    } else {
      navigate("home");
    }
  } catch (err) {
    toast("Không kết nối được backend cục bộ");
    navigate("home");
  }

  // Continuous non-intrusive background updater + Sora Cloud status sync + Jam check
  refreshCloudStatus(false);
  window.__refreshJamStatus?.();
  setTimeout(() => checkUpdatesSilently(true), 2500);
  setInterval(() => checkUpdatesSilently(true), 120000);
  window.addEventListener("focus", () => checkUpdatesSilently(false));
}

boot();
