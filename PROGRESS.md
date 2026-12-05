# Spotube Vibe — Trạng Thái Dự Án & Nhật Ký Hoàn Thành

- **Thời gian hoàn thành**: `2026-12-05 16:26 (+07:00)`

### Hybrid Search Queue, Lyrics Sync Đa Nguồn & Đa Giao Diện Multi-Theme Studio (`v1.5.0` - `2026-12-05 16:26`):
- **Hàng đợi Search thông minh (`ytm_service.get_hybrid_radio` + `playSearchTrackHybrid`)**:
  - Khi bấm phát bài từ trang Search (ví dụ `"taivisao"`), phát ngay bài đó và tự trộn hàng đợi **Hybrid**: tối đa **4 bài khác của cùng tác giả** (`RPT MCK`: *Chìm Sâu*, *TAY TO*, *SODA*, *Anh Đã Ổn Hơn*) xen kẽ tự nhiên với các bài liên quan từ **nhiều nghệ sĩ khác** (*Hà Nội — Obito*, *Muốn anh đau — Winno*, *Quay Xe — Wxrdie*, *Bigcityboi — Binz*...), lọc sạch toàn bộ bản cover/remix/reup trùng tên bài vừa tìm.
- **Mở rộng nguồn Lyrics & Đảm bảo Sync chuẩn (`backend/lyrics_service.py`)**:
  - Bổ sung nguồn **`YTMusic Synced` (Musixmatch/LyricFind)** qua client công khai `_ytm_public.get_lyrics(..., timestamps=True)` (vượt lỗi HTTP 400 của `_ytm_auth`), hỗ trợ khớp cả video YouTube với bài chính thức trên YTM nếu thời lượng lệch `<= 6s`.
  - Bổ sung truy vấn không dấu tiếng Việt vào `build_query_variants`, hỗ trợ fallback phụ đề `.vtt`, ưu tiên phụ đề **YouTube CC trực tiếp trên video** nếu nguồn DB lệch intro quá `6s` (đã verify `SUPERCAR` Audio `155s` bắt đầu `1.8s` từ NetEase vs MV `173s` bắt đầu `11.686s` từ YouTube CC).
  - Xóa bản ghi override Trung Quốc bị lưu nhầm trước đây cho `L9igl6Q7LM4` (`SUPERCAR`) và bổ sung nút **`↻ Tìm lại`** (`DELETE /api/lyrics/override/{id}`) trong Now Playing.
- **Đa chế độ giao diện (`Multi-Theme UI Studio`, mặc định vẫn là `Obsidian Dark`)**:
  - Bổ sung **7 phong cách thiết kế**: `Obsidian Dark` (mặc định `#0b0b0d`), `Liquid Glass`, `Aurora & Mesh`, `Claymorphism 3D`, `Velvet Sunset`, `Neon Synthwave`, và `Frost Daylight`.
  - Đổi theme tức thì không dừng nhạc qua nút Bảng màu ở góc trên hoặc gallery trực quan trong **Settings**, tự động lưu vào `data/state.json`.

### Tối ưu tốc độ Search, Cold-Start ngoài hàng đợi, mở rộng Home & Port Rust (`v1.4.0` - `2026-12-05 16:05`):
- **Tăng tốc tìm kiếm (`ytm_service.search_youtube` + `app.js`)**: Đua song song HTTP keep-alive Innertube (`www.youtube.com/youtubei/v1/search`) với YTM `videos` + giảm debounce tìm kiếm còn `200ms`. Tìm `"biên giới long bình"` nguồn `YouTube (Mọi video/remix)` trả về **25 kết quả trong `1.12s`** trên UI thật.
- **Phát tức thì bài ngoài hàng đợi (`audio_engine.py` + `POST /api/prewarm` + `server.py`)**:
  - Tái sử dụng pool `YoutubeDL` (`_ydl_pool`) tránh khởi tạo lặp lại.
  - Prewarm top-4 kết quả hiển thị (`mode="resolve"`) + hover prewarm `75ms` tải sẵn `512 KB` đầu vào RAM (`_head_cache`, `HEAD-HIT` trong **`3.06ms`**).
  - Truyền phát phân đoạn `1.5 MB` Range windows (`iter_range_windows`) né bóp băng thông GET đơn của YouTube → bấm bài chưa cache ngoài hàng đợi phát ngay sau **`0.30s–0.41s`**.
- **Mở rộng trang Home (`get_home(limit=12)`)**: Hiển thị **12 danh mục đề xuất cá nhân** (tối đa `20` mục/kệ) dạng kệ cuộn ngang mượt mà kèm nút `‹ / ›`, vẫn tải trong **`3.18ms`** từ cache đĩa (`data/home_cache.json`) + Stale-While-Revalidate.
- **Tăng tốc Rust (PyO3) bằng `EL4CTEO/fast-anything`**:
  - `score_candidate`: **6.8× nhanh hơn** (`17.0µs` → `2.5µs`, đạt `800/800` test tương đương).
  - `parse_lrc`: **2.8× nhanh hơn** (`19.3µs` → `7.0µs`, đạt `708/708` test tương đương).
  - Benchmark toàn cục `bench_workload.py`: **`1.09s` → `508ms`** (**2.1× nhanh hơn**, A/A `±1.4%`), giữ nguyên fallback Python khi `FAST_ANYTHING_DISABLE=1`.

### Nâng cấp Updater liên tục & không gián đoạn trải nghiệm (`v1.3.2` - `2026-12-05 15:22`):
- **Luôn tự kiểm tra khi app đang mở**: Kiểm tra bản mới khi mở app (sau 2.5s), tự động kiểm tra định kỳ mỗi **2 phút** trong suốt quá trình mở app và khi cửa sổ lấy lại focus.
- **Cập nhật 0% gián đoạn — không dừng nhạc, không reset app**:
  - Bấm **`↑ Cập nhật v...`** ở thanh trên hoặc **`Cập nhật ngay`** trong Settings sẽ tải và ghi đè file mới xuống ổ đĩa (`data/` & `runtime/` giữ nguyên), hot-reload stylesheet `styles.css` và hot-reload các service backend (`ytm_service`, `lyrics_service`, `updater`) ngay tại chỗ.
  - **Kiểm chứng thực tế khi đang phát nhạc**: Trước khi bấm (`cur=1.85s`, `paused=False`) → sau khi cập nhật (`cur=3.35s`, `paused=False`, `view=nowplaying`, `ver=1.3.3`) — nhạc chạy liên tục không khựng, không đóng/mở lại app (`ZERO_INTERRUPTION_UPDATER_VERIFIED=TRUE`).

### Bổ sung Nguồn YouTube đầy đủ & Bộ tự động cập nhật qua GitHub (`v1.3.0` - `2026-12-05 15:01`):
- **Nguồn tìm kiếm toàn bộ YouTube (`ytm_service.search_youtube`)**: Thêm tab **`YouTube (Mọi video/remix)`** trong trang Search dùng Innertube trực tiếp (~`0.77s–1.23s`), tìm được mọi bản remix, cover, speed-up, live, fan-upload không có trên YouTube Music; đồng thời hỗ trợ **dán trực tiếp link `youtube.com` / `youtu.be` / `music.youtube.com`** vào ô Search để phát ngay.
- **Bộ tự động cập nhật (`backend/updater.py` + `version.json`)**: Kiểm tra bản mới từ GitHub, tải gói zip nhẹ (~100–200 KB) và ghi đè chỉ mã nguồn ứng dụng (`main.py`, `backend/`, `frontend/`, `assets/`, `version.json`), **giữ nguyên 100%** dữ liệu cá nhân (`data/`) và `runtime/`, hỗ trợ nút **Cập nhật ngay** + tự khởi động lại trong `Settings`.
- **Git Repo local**: Đã khởi tạo Git tại `E:\Spotube` (branch `main`, commit `e08b9bb`, `.gitignore` chặn tuyệt đối `data/` và thông tin đăng nhập). Chỉ cần `gh auth login` (hoặc tạo repo trống trên GitHub rồi `git push`) là đồng bộ cập nhật cho mọi máy.
- **Bản nén Portable gửi bạn**: `E:\Spotube_Portable.zip` (`19.44 MB`, tích hợp sẵn `runtime/` độc lập, không cần cài Python trên máy nhận, đã giữ nguyên dữ liệu YouTube Music và kiểm chứng khởi chạy thành công không cần Python hệ thống).
- **Thư mục mã nguồn mới**: `E:\Spotube` (đã di dời toàn bộ từ ổ C sang `E:\Spotube` và xóa bản cũ)

### Di dời toàn bộ dự án sang `E:\Spotube` (`2026-12-05 12:24`):
- Chuyển toàn bộ mã nguồn, `.venv`, `data/` (gồm phiên YouTube Music, hàng đợi 410 bài, cache nhạc 26 bài, `home_cache.json`, `lyrics_overrides.json`), `assets/` và `Spotube.exe` sang **`E:\Spotube`**.
- Cập nhật shortcut **Desktop** & **Start Menu** trỏ thẳng về `E:\Spotube\Spotube.exe` và xóa sạch thư mục cũ ở ổ C.
- Sửa luôn lỗi cross-thread `BrowserView.Icon` trong `main.py` — kiểm chứng mở qua `Desktop\Spotube.lnk` → **`window SHOWN on screen` & `UI loaded` trong ~1 giây**, `cacheDir = E:\Spotube\data\music_cache`, `authenticated=True`, `Home sections=3` (`E_SPOTUBE_EXE_VERIFIED=TRUE`).

### Bổ sung YouTube Official MV Timed Subtitles (`YouTube CC`) & Verify toàn diện (`2026-12-05 11:41`):
- **Chống khớp nhầm ca sĩ tuyệt đối**: Với bài có ca sĩ thật (không phải kênh reup/cover), mọi ứng viên lệch hoàn toàn ca sĩ (`Zach Templar` cho `SUPERCAR / Sơn Tùng M-TP`, `Trung Quân` cho `Lạc Quan / Wowy, Karik`) bị loại cứng (`-50.0`).
- **Nguồn `YouTube CC` cho bài mới ra mắt**: Tự động trích phụ đề timed `json3` từ video hoặc MV chính thức của bài hát (`vi` → `en` → `ja` → `ko`). Kết quả thực đo: `SUPERCAR — Sơn Tùng M-TP` lấy chuẩn **`YouTube CC • 77 dòng`** (*"Uh áo da kính đen khiến em mê tít / Vít ga lắc vai lái theo nhịp beat..."*).
- **Tăng tốc Search**: Chuyển `search()` sang dùng `_client()` có sẵn `x-goog-visitor-id` → không còn lỗi timeout 9s (`0.57s` trả 9 kết quả).
- **Tổng kiểm định đạt 100%**: Home `3.1ms`, Search `0.57s`, Stream HIT `5.0ms`, Auto-Next `~0ms`, Icon xanh lá `Spotube.exe` (`WM_GETICON` + `IPropertyStore`), Dark Windows 11 Titlebar + Maximize `IsZoomed=True`, đăng nhập YouTube Music gốc hoạt động chuẩn.

### Sửa triệt để Icon Taskbar & tăng tốc Home tức thì (`2026-12-05 11:34`):
- **Icon Taskbar không còn hiện Python**: Biên dịch file chạy native **`Spotube.exe`** nhúng sẵn icon `spotube_vibe.ico`, cập nhật shortcut Desktop & Start Menu trỏ thẳng tới `Spotube.exe`, đồng thời gắn `webview.start(icon=...)`, `Form.Icon`, `SetClassLongPtrW(GCLP_HICON)` và `SHGetPropertyStoreForWindow` (`PKEY_AppUserModel_RelaunchIconResource = Spotube.exe,0`) trong `main.py`.
- **Tăng tốc trang Home từ treo 30s → `1.9ms`**:
  - Giảm số continuation gọi YouTube Music (`limit=3`, timeout cứng `(5s, 9s)` không bao giờ treo 30s) → tải mới hoàn toàn chỉ còn **`0.94s`**.
  - Lưu cache Home xuống ổ đĩa (`data/home_cache.json`) + cơ chế **Stale-While-Revalidate** + **pre-warm ngầm lúc khởi động** → bấm vào Home mở ngay trong **`1.9ms`** và tự làm mới dữ liệu ngầm không gây khựng.

### Bổ sung Đăng nhập / Đổi tài khoản / Đăng xuất YouTube Music gốc (`2026-12-05 11:28`):
- Thêm nút trạng thái **`YouTube • Đã kết nối`** / **`Đăng nhập YouTube`** ngay góc dưới thanh bên trái (Sidebar) và thẻ **Tài khoản YouTube Music** trong **Settings** (`Đổi tài khoản YouTube` / `Đăng nhập YouTube Music`, `Đăng xuất`, và tùy chọn dán Cookie thủ công dự phòng).
- Tích hợp cửa sổ đăng nhập Google/YouTube Music gốc (`DesktopBridge.open_ytmusic_login`) dùng `Edge WebView2 CookieManager` tự bắt cookie phiên đăng nhập (`SAPISID`/`__Secure-1PSID`), tự lưu vào `data/ytmusic_session.json`, tự đóng cửa sổ và làm mới thư viện ngay lập tức.
- Đã kiểm chứng thực tế: giao diện Settings + Sidebar hiển thị rõ nét, bấm đăng nhập mở thành công cửa sổ native `"Đăng nhập YouTube Music"` (`AUTH_UI_AND_POPUP_VERIFIED=OK`).

### Kiểm định toàn bộ & sửa đối khớp lời bài hát (`2026-12-05 11:22`):
- Bổ sung lọc từ rác YouTube không cần dấu ngoặc (`MV`, `Lyrics`, `HD`, `4K`, `Vietsub`), hỗ trợ dấu gạch dọc full-width tiếng Nhật `｜`, cắt số thứ tự đầu bài (`04 ...`), lọc dòng credit tiếng Trung của NetEase (`作曲 : ...`), chuẩn hóa `MTP → M-TP` và bộ chấm điểm đối khớp nghiêm ngặt (`score_candidate`: tên bài + ca sĩ + thời lượng, ngưỡng `>= 58.0`).
- Kiểm tra chéo 22 bài thật trong hàng đợi: `Em Đừng Đi Sơn Tùng MTP MV Lyrics HD` khớp chính xác **Sơn Tùng M-TP (61 dòng)**, `ビンクスの酒｜ONE PIECE Cover` khớp **36 dòng**, `04 Chiec Khan Gio Am` khớp **Khánh Phương (71 dòng)**, từ chối sạch trường hợp khớp nhầm khác ca sĩ (`Lạc / Trung Quân` cho bài `Lạc Quan / Wowy, Karik`).

### Nâng cấp Engine Synced Lyrics đa nguồn (`2026-12-05 11:16`):
- Nâng cấp `backend/lyrics_service.py`: làm sạch tên bài YouTube tự động (`(feat.)`, `(dongvui harmony)`, `| Anime Cover`, `- speed up`, `/ run now`, `M/V`) + chuỗi tìm đa nguồn **LRCLib → NetEase Cloud Music → YouTube Music**.
- Tỷ lệ tìm thấy lời đồng bộ thực đo trên 9 bài khó (gồm cả `chạy ngay đi - speed up`, `Ame Wo Matsu`, `ビンクスの酒 | ONE PIECE Cover`): **9/9 bài (100%)**.
- Bổ sung trên giao diện Now Playing: huy hiệu nguồn (`LRCLib` / `NetEase`), nút chỉnh lệch nhịp lời (`-0.5s / +0.5s` lưu riêng từng bài), tự động hiện lời Plain nếu bài chưa có lời Synced, và công cụ **`🔍 Tìm lời`** cho phép chọn lời đồng bộ thủ công lưu vĩnh viễn tại `data/lyrics_overrides.json`.
- **Thư mục mã nguồn**: `C:\Users\Hoan Thien\.gemini\antigravity\scratch\spotube-vibe`
- **Shortcut duy nhất trong máy (đã gỡ sạch Spotube 6.1.0 cũ)**:
  - Desktop: `Spotube.lnk`
  - Start Menu: `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Spotube.lnk`

### Cập nhật hợp nhất (`2026-12-05 11:02`):
- Đã lưu độc lập phiên YouTube Music vào `data/ytmusic_session.json` (không còn phụ thuộc dữ liệu Spotube cũ) và đồng bộ trọn vẹn 410 bài trong hàng đợi + âm lượng mặc định `0.85`.
- Đã tắt và gỡ cài đặt hoàn toàn **Spotube 6.1.0 cũ** (`AppData\Local\Programs\spotube\spotube.exe` đã bị xóa sạch).
- Xóa các shortcut trùng lặp, chỉ giữ **1 app `Spotube` duy nhất** trên Desktop & Start Menu với icon đen viền xanh lá riêng (`assets/spotube_vibe.ico`).
- Khắc phục xung đột biến môi trường `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` trong `main.py` và bảo vệ fallback `try/except` trên các API thư viện.
- Đã chạy kiểm chứng sau khi gỡ Spotube cũ: mở bằng `Desktop\Spotube.lnk` → `window SHOWN on screen`, `authenticated=True`, `queue=410`, `vol=0.85`, tải đầy đủ 4 playlists (`Liked Music`, `the most playlist`, `2025 Recap`, `Cozy Playlist`), `UNIFIED_SPOTUBE_VERIFIED=TRUE`.

---

## 1. Trạng Thái Hiện Tại (Current State)

Ứng dụng desktop độc lập **Spotube Vibe** đã hoàn thiện, chạy trực tiếp bằng cửa sổ Windows native (`PyWebView / Edge WebView2` + `FastAPI` nhúng nền + `pythonw.exe`, **không mở trình duyệt, không mở cửa sổ terminal**).

### Các tính năng đã hoạt động đầy đủ:
- **Đồng bộ tự động từ Spotube 6.1.0**:
  - Tự đọc cookie phiên YouTube Music từ `spotube_plugins.preferences_pb` (đã đồng bộ Home cá nhân hóa, `Liked Music`, `the most playlist`, `2025 Recap`, `Cozy Playlist`, Albums, Artists).
  - Tự import toàn bộ hàng đợi `410 bài` hiện có từ `spotube_audio_player_queue.preferences_pb`.
- **Engine chuyển bài tức thì (Giải quyết triệt để lỗi không chuyển bài & chờ lâu)**:
  - **Fast Multi-Client Resolver**: Dùng `yt-dlp` với client `mediaconnect` → `android_music` → `android` → `default` (giải mã luồng Opus 143kbps trong `~0.84–1.0s`).
  - **Chunked Range Prefetcher (32.5 MB/s)**: Vượt giới hạn bóp băng thông single-GET của YouTube, tải trọn bài kế tiếp vào cache ổ đĩa trong `~0.14s` (cả 2 bài 7.28 MB xong trong `1.72s`).
  - **Dual-Deck Gapless Player (`deck-a` & `deck-b`)**: Khi bài hiện tại đang phát, Deck dự phòng tự nạp sẵn bài kế tiếp từ local cache (`standbyReady: 4` / `HTTP 206 HIT ~7.9ms`). Hết bài là hoán đổi deck tức thì (~0ms).
  - **Triple-Redundant End-of-Track Guard**: Kết hợp sự kiện `ended`, bộ giám sát `watchdogTick` mỗi `150ms` (bắt trường hợp stream WebM dừng trước `duration - 0.18s`), và tự làm mới URL / tự bỏ qua bài lỗi nếu bị stall quá 8 giây.
  - **Endless Playback (Auto-Radio)**: Tự động bổ sung bài liên quan từ YouTube Music khi hàng đợi còn ≤ 2 bài.
- **Giao diện & trải nghiệm đầy đủ**:
  - Now Playing với lời bài hát **Synced** (tự cuộn & highlight theo nhịp, click vào dòng lời để tua) và **Plain** (qua LRCLib).
  - Home, Search (Songs / Albums / Artists / Playlists), Library (Playlists / Liked Songs / Albums / Artists), Local Tracks, Downloads, Slide-Over Queue Drawer hiển thị huy hiệu `0ms` / `Ready`, và Settings.
  - Hỗ trợ Windows Media Session (phím Play/Pause/Next/Prev trên bàn phím) và phím tắt nhanh (`Space`, `Ctrl+←/→`, `←/→`, `Q`, `L`, `M`, `Ctrl+K`).

---

## 2. Kết Quả Kiểm Chứng Thực Tế (Verification Evidence)

| Hạng mục kiểm thử | Kết quả thực đo |
| :--- | :--- |
| Đồng bộ YouTube Music & Queue | `authenticated=True`, import `410` bài, `4` playlists cá nhân |
| Resolve luồng audio `mediaconnect` | `0.84s – 0.93s` (Opus 143kbps WebM, HTTP 206) |
| Chunked Range Prefetch Cache | `4.45 MB` trong `0.14s` (`32.5 MB/s`); 2 bài `7.28 MB` trong `1.72s` |
| Stream HIT từ local cache | `HTTP 206`, `X-Spotube-Cache: HIT`, `7.92ms` |
| Live EOF Auto-Advance (PyWebView thật) | Tua tới `-1.5s` cuối bài `happier` → tự chuyển sang `một triệu like - Đen` trong `1.61s` (~0ms độ trễ chuyển), phát tiếp liên tục (`paused=False`), đồng thời tự nạp sẵn bài #3 (`Khu Tao Sống`, `standbyReady=4`) |
| Kiểm định thị giác đa màn hình | Đã kiểm tra ảnh chụp thực tế của Now Playing, Playing + Queue Drawer, Auto-Advanced Track #2 (có lời Việt đồng bộ), Home, Playlists và Settings |

---

## 3. Lưu Ý / Hạn Chế Nhỏ
- Khi cookie YouTube Music hết hạn trong tương lai, chỉ cần đăng nhập lại trên Spotube cũ hoặc bấm **Đồng bộ lại** trong mục `Settings`.
- Thư mục cache mặc định giới hạn `1500 MB` tại `data/music_cache` (tự động dọn LRU và có nút **Xóa Cache** trong `Settings`).
