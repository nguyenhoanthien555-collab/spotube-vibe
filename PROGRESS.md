# Sora — Trạng Thái Dự Án & Nhật Ký Hoàn Thành

### Phát hành chính thức **Sora PC v1.11.4 (`?v=27`)** (`2026-12-20 21:38 (+07:00)`)

- Đóng gói và đẩy [Sora_Setup.exe](file:///E:/Spotube_released/Sora_Setup.exe) + `version.json` (`1.11.4`) + `README.md` sang `E:\Spotube_released` (`nguyenhoanthien555-collab/Spotube_released`) — gồm bản vá tìm kiếm ẩn danh (`55043d1`) không ghi rác vào lịch sử YouTube cá nhân và debounce tìm kiếm `350ms`.
- Cập nhật quy tắc lâu dài trong [AGENTS.md](AGENTS.md) và [RELEASE_RULES.md](RELEASE_RULES.md): **sau mỗi lần update đã kiểm chứng, luôn luôn tự động tăng version, build và đẩy release để test Auto-Update ngay**.

### Sửa lỗi tìm kiếm Sora ghi rác từng ký tự vào lịch sử YouTube cá nhân (`2026-12-20 21:24 (+07:00)`)

- **Nguyên nhân**: [backend/ytm_service.py](backend/ytm_service.py) gọi `self._client().search(...)` (có cookie `ytmusic_session.json` của người dùng) cho `search()`, `search_youtube()` và tìm kiếm bài liên quan của Radio. Do ô tìm kiếm PC gửi request theo kiểu live-as-you-type (`200ms`), mỗi ký tự gõ (`l`, `lối`, `lối nh`, `lối nhl`, `lối nhlo`, `lối nhlor`, `lối nhỏ`...) đều bị Google lưu vào lịch sử tìm kiếm YouTube thật. *(Mobile `youtube.rs` dùng `post_music` ẩn danh nên không tự ghi.)*
- **Đã sửa**:
  - Chuyển cả 3 điểm gọi `.search(...)` trong [backend/ytm_service.py](backend/ytm_service.py) (`search()`, `search_youtube()`, `get_related_tracks()`/`_pull_artist()`) sang `self._ytm_public.search(...)` (ẩn danh, không đụng lịch sử tìm kiếm tài khoản; giữ nguyên `self._client()` cho Home, Library, Playlist, Liked Songs).
  - Tăng nhẹ debounce ô tìm kiếm PC trong [frontend/app.js](frontend/app.js) từ `200ms` → `350ms`.
  - Thêm test hồi quy `test_search_uses_public_client_never_auth_history` trong [tests/test_stream_and_radio.py](tests/test_stream_and_radio.py).
- **Kiểm chứng**:
  - `node --check frontend\app.js`: OK.
  - Python unit tests: **45/45 OK** (`4.431s`).
  - Đã đồng bộ sang `E:\Spotube\` (giữ nguyên `data/`, `.venv/`, `E:\Spotube_released`; chưa nâng `v1.11.4`).

### Phát hành chính thức **Sora PC v1.11.3 (`?v=26`)** (`2026-12-20 20:23 (+07:00)`)

- Đóng gói và đẩy [Sora_Setup.exe](file:///E:/Spotube_released/Sora_Setup.exe) + `version.json` (`1.11.3`) + `README.md` sang `E:\Spotube_released` (`nguyenhoanthien555-collab/Spotube_released`) theo yêu cầu test trực tiếp qua Auto-Update từ anh.
- Bao gồm toàn bộ bản vá phát nhạc PC (khắc phục sticky `403` / `10054` bằng socket mới `Connection: close`, khóa mismatch format/độ dài khi resume, cô lập session đa thread, thăm dò song song, watchdog nạp lạnh `25s` / stall `10s`) và toàn bộ bản vá audit P0/P1/P2 (`541ae36`).

### Khắc phục triệt để lỗi PC không phát được bài / tự skip (`2026-12-20 19:32 (+07:00)`)

- **Nguyên nhân gốc đo trực tiếp từ `E:\Spotube\data\sora.log` & kiểm tra live trên mạng hiện tại**:
  1. **Pooled `keep-alive` socket dính `403` liên tiếp trên `googlevideo.com`**: trên mạng egress WARP/VPN (`ip=104.28.237.74`), `requests.Session` tái sử dụng socket bị dính `403` hàng loạt (`403, 403, 403, 200`), trong khi gửi `Connection: close` (socket TCP mới) đạt **`6/6` `200 OK`**. Điều này làm `_probe_stream_url()` loại nhầm format trực tiếp (`251/140/250/249/18`) ép rơi sang HLS chậm (8–16s) và làm `iter_hls_audio()` trả `got=0` trên **5/10 bài**.
  2. **Ghép nhầm format / độ dài khi resume giữa chừng**: `iter_range_windows()` gọi `resolve_stream(force_refresh=True)` khi đứt `10054` / `403` nhưng không kiểm tra `ext`, `is_hls`, `content_length` khớp luồng gốc → hỏng container hoặc `RuntimeError: Response content shorter than Content-Length` → `<audio>` lỗi & tự skip.
  3. **Watchdog frontend cắt sớm luồng đang nạp**: `DualDeckEngine.watchdogTick()` cắt luồng sau `8.2s` ngay cả khi đang resolve lạnh (`readyState < 2`), không reset `lastTimeCheck`, làm hủy luồng HLS/uncached hợp lệ và tự skip.
  4. **Lỗ hổng nhỏ trong `server.py` & `audio_engine.py`**: dùng chung 1 `requests.Session` trên nhiều thread; `open_range()`/`iter_hls_audio()` fail trả thẳng `502` mà không thử refresh/alternate; `_download_chunked_range()` chấp nhận `HTTP 200` khi `offset > 0`; suffix range `bytes=-N` khi `total_len == 0` gửi `206` không có `Content-Range`; `prefetch_tracks([video_id])` thay vì `[effective_id]`.
- **Thay đổi đã thực hiện**:
  - [backend/audio_engine.py](backend/audio_engine.py): thêm `_get_http()` cô lập `requests.Session` theo thread (giữ `self._http` trên owner thread); retry kèm `Connection: close` trên `_probe_stream_url`, `iter_hls_audio` (4 lần cho mỗi segment), `iter_range_windows` (thử lại cùng URL trước khi re-resolve tốn thời gian), `_download_chunked_range`; thêm `_resolve_matching_for_resume()` cấm ghép lệch `ext`/`content_length`/HLS; từ chối `HTTP 200` tại `offset > 0`; chặn vòng lặp retry vô hạn (`max_stream_retries = 3`); thăm dò song song các format direct/muxed trong `_try_auth_clients()`; dọn `.part` lỗi trong `_prefetch_worker()`; thêm log 1 dòng `STREAM:`.
  - [backend/server.py](backend/server.py): thử 1 lần `force_refresh=True` và `_try_alternates()` khi `open_range()` hoặc HLS lỗi; sửa suffix range khi chưa rõ độ dài về `200`; sửa `prefetch_tracks([effective_id])`; ghi log lỗi 1 dòng để dễ chẩn đoán.
  - [frontend/app.js](frontend/app.js): phân biệt lúc nạp đầu (`25s`) với stall giữa bài (`10s`) trong `watchdogTick()`; reset `lastTimeCheck`/`loadStartedAt` khi đổi bài hoặc retry; cho phép retry giữ `currentTime` khi đứt luồng giữa bài.
  - [tests/test_audio_stream.py](tests/test_audio_stream.py) & [tests/test_pc_playback_stability.py](tests/test_pc_playback_stability.py): thêm 6 test hồi quy (khóa mismatch format/length/HLS, retry cap, HTTP 200 ở offset > 0, cô lập session đa thread, `Connection: close` recovery, refresh `open_range`, suffix range, `prefetch_tracks([effective_id])`).
- **Kiểm chứng thực tế**:
  - `node --check frontend\app.js`: OK.
  - Python unit tests: **44/44 OK** (Rust fast path & `FAST_ANYTHING_DISABLE=1`).
  - Live probe 10 bài thật trong hàng đợi/nhật ký (`SPTUEeGW50E`, `5tSchTXKh0s`, `apqe_u3VJQ4`, `CHw1b_1LVBA`, `Se2WEh2pPjc`, `zepHPnUDROE`, `yET2SBRuNm0`, `B3wR-ZVe0Rw`, `z5Jc7KiTLbs`, `-Qmd0_jO5fM`): **`10/10` phát/tải qua mốc `1 MB` / HLS** (**8/10** direct HTTPS `webm`/`m4a` chỉ ~5–6s + **2/10** HLS `524 KB` OK; trước sửa bị **5/10 `got=0`**).
  - Đã đồng bộ sang `E:\Spotube\` (giữ nguyên `data/`, `.venv/`, `E:\Spotube_released`; chưa nâng version chờ anh duyệt phát hành).

### Audit toàn dự án (3 agent song song) & sửa hàng loạt lỗi P0/P1/P2 (`2026-12-20 18:27 (+07:00)`)

- **PC Frontend** ([frontend/app.js](frontend/app.js), [frontend/features.js](frontend/features.js), [frontend/jam_voice.js](frontend/jam_voice.js), [frontend/styles.css](frontend/styles.css)):
  - **Voice Auto-Duck (`Giảm nhạc`)**: gắn `window.player = player; window.appState = appState;` để `jam_voice.js` giảm âm lượng thật khi có người nói (kèm cờ `anyRemoteSpeaking` từ Firestore fallback).
  - **WebRTC `join()`/`leave()` race & retry offer**: kiểm tra `mySid === this.sessionId && this.connecting` sau mỗi `await`, giải phóng mic nếu đã thoát; answerer so khớp `offerSig` thay vì chỉ `sessionId` để nhận lại offer retry sau `failed`.
  - **XSS & bảo vệ DOM**: `esc()` escape thêm `'` → `&#39;`; escape `data.folders` trong `renderLocalTracksView()`; bỏ inline `onerror` ở Top Nghệ sĩ (`stats`) thay bằng `addEventListener("error")` an toàn; kiểm tra `appState.view === "stats"` trong `catch`.
  - **Sora Jam & Playback**: sửa `updateDspIndicator()` + CSS trỏ sang `#btn-np-dsp.dsp-on`, bỏ listener chết `#btn-dsp`; sửa `fadeDeckIn()` không giảm âm lượng kép khi DSP bật; `prepareGuardTimer` tự re-render nút `Thử lại`; `#btn-jam-retry-track` dùng đúng `currentIndex`, giữ `autoplay: false` khi `preparing` & reset `reportedEpoch`; bổ sung `syncPhase`/`readyMap`/`failedTrackId` vào `nextKey`; sửa stream error retry giữ `currentTime` qua `loadedmetadata`; hủy crossfade khi pause; thêm sequence guard & cập nhật cục bộ `#jam-search-results`; đóng `#sora-cloud-modal` dọn `_cloudPollTimer`; xóa `.jam-roles-modal` trong `__closeAllPopups`; debounce seek scrubber khi kéo (`mouseup`); token hóa `setImgWithFallback()`; bỏ qua phím tắt trong `<select>` / `contentEditable`; sửa `classList.remove("active", false)`.
- **PC Backend** ([backend/server.py](backend/server.py), [backend/audio_engine.py](backend/audio_engine.py), [backend/sora_jam.py](backend/sora_jam.py), [backend/sora_cloud.py](backend/sora_cloud.py), [backend/spotube_sync.py](backend/spotube_sync.py), [backend/updater.py](backend/updater.py)):
  - **Bảo mật API & Updater**: thu hẹp CORS về `^https?://(127\.0\.0\.1|localhost)(:\d+)?$`; khóa `/api/local-stream`, `/api/local-cover`, `/api/themes/custom-wallpaper` vào danh sách thư mục cho phép (`_is_path_in_allowed_roots`); chống SSRF khi tải cover nhúng tag (chỉ `https://` allowlist, `allow_redirects=False`, giới hạn `5 MB`); chống zip-slip khi giải nén update zip + dọn file `.exe` lỗi; dùng file `.tmp` duy nhất cho cache hình nền.
  - **Audio / YTMusic / Cloud**: `clear_ytmusic_cookies()` ghi cờ `signedOut: true` (không tự đăng nhập lại từ Spotube 6.x cũ); HLS `_parse_m3u8_media_segments` giữ `#EXT-X-MAP`, lọc `\t`/`\r` trong cookiefile, đóng `proc.stdout` trong `finally`; không để `audio_format="m4a"` làm bẩn `_prefer_auth_until` / `_bad_streams`; `download_track` dùng `shutil.copy2` thay vì đọc toàn bộ vào RAM; `sora_cloud._load()` khôi phục `homePicks`/`homeFeatured`/`homeUpdatedAt`; thêm `themeCustom` vào `_sync_keys`; hot-reload `/api/update/apply` cập nhật lại `sora_cloud.ytm_service` / `mood_flow.ytm_service`, dọn pool cũ & gắn `needsRestart: True` cho module lõi.
  - **Sora Jam**: không tụt quyền `Cloud → Guest` khi đang ở trong phòng gặp lỗi refresh token tạm thời; `_fs_list` hỗ trợ `nextPageToken` (tối đa 5 trang); `_mutate_room` bỏ qua PATCH khi mutator trả `False` (tránh ghi rỗng & tăng `revision` vô ích trong Ready-Barrier); `calibrate_clock()` xóa `_samples` cũ; `create_room()`/`join_room()` gọi `_clear_local_room_state()` tránh rò voice phòng cũ; `kick_member()` kiểm tra regex `tuid`, dọn `memberSessions`/`memberAvatars` & xóa `voice_peers/{tuid}`; `update_voice_state()` kiểm tra lại `_in_voice` trước khi auto-rejoin khi 404; `control_playback("sync")` dọn `prepareDeadlineMs`/`readyMap`.
- **Mobile Rust / Slint / Android** ([mobile/src/jam.rs](mobile/src/jam.rs), [mobile/app/src/jam_client.rs](mobile/app/src/jam_client.rs), [mobile/app/src/lib.rs](mobile/app/src/lib.rs), [mobile/app/src/stream_proxy.rs](mobile/app/src/stream_proxy.rs), [mobile/app/ui/sora.slint](mobile/app/ui/sora.slint), [mobile/app/ui/jam.slint](mobile/app/ui/jam.slint), [SoraPlaybackService.java](mobile/app/android/java/app/soravibe/mobile/SoraPlaybackService.java), [SoraVoiceEngine.java](mobile/app/android/java/app/soravibe/mobile/SoraVoiceEngine.java), [AndroidManifest.xml](mobile/app/android/AndroidManifest.xml)):
  - `SoraPlaybackService.java`: sửa tap notification mở đúng `SoraMainActivity.class` (trước trỏ nhầm `NativeActivity`), sửa đảo icon nhỏ play/pause.
  - `SoraVoiceEngine.java` + `lib.rs`: không gửi `LeaveVoice` khi mới hiện hộp thoại xin quyền; phát `"permission_granted_rejoin"` để Rust tự gửi lại `JamCmd::JoinVoice` vào `voice_peers`.
  - `jam_client.rs` + `jam.rs` + `lib.rs`: `join_room` trả `Err` nếu hết 3 lần retry CAS; `begin_track_prepare` trả `syncPhase: "paused"` khi bài đang nạp tạm dừng (khớp PC); `DRIFT_SEEK_LEAD_MS = 100` & `normalize_room_code` lọc ký tự đặc biệt khớp PC; `report_sync_ready` truyền `cached_members = None`; khôi phục âm lượng trên `JamLeft`/`JamKicked` và khi thoát `preparing`; kiểm tra lại room/epoch/track trước khi nổ `jam_scheduled_start_at`; sửa `jam_notice_set_at` khi `JamKicked`; sửa `parse_hex_color` kiểm tra `is_ascii()` tránh panic UTF-8; xóa `LAST_PREFETCH_ID` khi resolve lỗi; thêm `android:allowBackup="false"`.
  - `sora.slint` + `jam.slint`: **khử lặp 6 bài** giữa lưới đầu và `Khám phá cho bạn` (`shelf-offset`); căn giữa thanh màu `mood-card` (`y: 8px`); `PointerEventKind.cancel` hủy drag thay vì fling; không khóa nút `Rời phòng` khi `busy`; tăng nút `Cài đặt` lên `30px`; giảm opacity nút `Gửi` disabled xuống `0.48`.
- **Kiểm chứng thực tế**:
  - JS syntax: `ALL_JS_OK` (`app.js`, `features.js`, `dsp.js`, `jam_voice.js`).
  - Python unit tests (`discover`): **44/44 OK** ở cả `FAST_ANYTHING_DISABLE=0` (`3.813s`) và `=1` (`3.666s`).
  - Rust core tests (`cargo test --manifest-path mobile/Cargo.toml --offline`): **49/49 OK**.
  - Android `x86_64` debug APK (`cargo apk2 build`): biên dịch, align & ký thành công (**0 Rust errors, 0 Rust warnings**).
  - Playwright Chrome sweep (13 màn hình + 6 nút/popup): **13/13 `ok: true`**, `overflowX: false`, **`0` pageErrors / consoleErrors / httpFailures** (`pc_audit_home.png`, `pc_audit_settings.png`, `pc_audit_stats.png`, `pc_audit_dsp_modal.png`).
  - Đã đồng bộ các file PC cập nhật sang `E:\Spotube\` (giữ nguyên `data/`, `.venv/`, `E:\Spotube_released`; chưa nâng version chờ anh duyệt phát hành).
- **Hạng mục còn lại (để đợt tiếp theo nếu anh muốn làm sâu hơn)**:
  - Ký số/SHA-256 bắt buộc cho PC `Sora_Setup.exe` & Mobile releases fallback + dedicated Android Release Keystore.
  - Deploy `firestore.rules` (khóa đọc `members`/`messages`/`voice_peers` cho thành viên trong phòng).
  - Đưa toàn bộ hàm ghi còn lại trên Mobile `jam_client.rs` (role/queue/kick/reaction/`UpdatePlayback`) qua `mutate_room_state_cas`.
  - Tách pool riêng cho `lyrics_service._youtube_timed_subtitles` & dọn `REQUESTS.Session` sang `threading.local()`.
  - Full report: [audit_report.md](C:/Users/Hoan%20Thien/.gemini/antigravity-cli/brain/53742d11-ab29-4d78-ac09-a3d0a2dc8613/audit_report.md).

### Phát hành chính thức **Sora Mobile v0.8.3 (`versionCode = 13`)** (`2026-12-20 16:40 (+07:00)`)

- **Sora Mobile `v0.8.3` (`versionCode = 13`)** (giữ nguyên PC `v1.11.2`):
  - Build ARM64 release (`NDK 30.0.16248370`, **0 Rust/Slint errors, 0 warnings**), strip & nén tối ưu.
  - Xuất [Sora-Android-ARM64.apk](file:///E:/Spotube_released/Sora-Android-ARM64.apk): `13,972,100` bytes (`13.32 MB`), SHA-256 `69ceb83cf89ceed1a807b211b52481c55aa615d04928b55f08427fd9d425a768`, cert SHA-1 `1aad3c31ea6fc6a924fa8992ce69f88fca1a3610` (khớp tuyệt đối `v0.7.0`–`v0.8.2`, cài đè giữ nguyên tài khoản).
  - Cập nhật [mobile_version.json](file:///E:/Spotube_released/mobile_version.json) (UTF-8 không BOM).

### Đơn giản hóa Mobile (Home, Settings, Sora Jam) & kiểm chứng live trên Android 15 (`2026-12-20 16:20 (+07:00)`)

- **Sora Jam Mobile** ([mobile/app/ui/jam.slint](mobile/app/ui/jam.slint), [mobile/app/src/lib.rs](mobile/app/src/lib.rs)):
  - Gom `Lời +/-` và `Trễ loa +/-` vào nút **`Cài đặt`** (`show-room-settings`, mặc định đóng).
  - Ẩn dãy emoji biểu cảm khi đang mở tab **Chat** để khung chat rộng và thoáng hơn khi bật bàn phím.
  - Thanh thông báo `notice` tự động ẩn sau **`4 giây`** (`jam_notice_set_at`) và có nút **`×`** tắt ngay.
  - Gom nhóm tin nhắn chat đều hơn (đồng bộ bo góc/viền/padding cho tin `grouped`), tăng độ rõ nút `Gửi` lúc disabled.
  - Đồng nhất chữ **`Mobile`** (viết hoa) ở Kênh thoại giống Thành viên.
  - Bỏ câu quảng cáo `"Đồng bộ < 300ms · Role kiểu Discord..."` ở Lobby Jam.
  - Làm mờ đều backdrop **Role Editor** (`#0a0d14cc`).
- **Cài đặt Mobile** ([mobile/app/ui/settings.slint](mobile/app/ui/settings.slint)): thu gọn lưới 22 theme vào **`ExpandRow` (`Chọn giao diện & hình nền (22)`)** mặc định đóng để nhìn ngay Tài khoản, Giao diện, Âm thanh & Offline.
- **Trang chủ Mobile** ([mobile/app/ui/sora.slint](mobile/app/ui/sora.slint)): chuyển **`Mood Flow`** từ lưới 3x2 thành **1 hàng cuộn ngang khóa trục (`clip: true`)** đẩy `Khám phá cho bạn` và `Tuyển tập nổi bật` lên ngay tầm mắt đầu tiên; bỏ nút Refresh khó hiểu ở header Home.
- **Kiểm chứng thực tế**:
  - Rust core tests (`cargo test --manifest-path mobile/Cargo.toml --offline`): **49/49 OK**.
  - Android `x86_64` debug APK (`cargo apk2 build`): **0 errors, 0 warnings**, align & ký sạch.
  - Chụp và tự kiểm tra trực tiếp trên emulator Android 15 **`Yuna_API35`** (`mob_clean_01_home.png`, `mob_clean_02_settings.png`, `mob_clean_03_jam_lobby.png`, `mob_clean_04_jam_chat.png`, `mob_clean_06_jam_settings_queue.png`, `mob_clean_07_queue_reactions.png`, `mob_clean_08_role_modal.png`): boot lạnh `954ms`, tất cả layout sạch gọn, không cắt chữ hay tràn khung. *(Chưa nâng version / chưa đụng `E:\Spotube_released` chờ anh duyệt phát hành bản mới.)*

### Phát hành chính thức **Sora PC v1.11.2** & **Sora Mobile v0.8.2 (`versionCode = 12`)** (`2026-12-20 12:15 (+07:00)`)

- **Sora PC `v1.11.2` (`?v=25`)**:
  - Xuất [Sora_Setup.exe](file:///E:/Spotube_released/Sora_Setup.exe): `29,668,864` bytes (`28.29 MB`), SHA-256 `e2e116b883eb021ae7486956b812d9cd9a9811162d4680b241d5ca0c3c8729ba`, kèm `version.json` & `README.md`.
  - Bỏ nút Tune (`#btn-dsp`) góc dưới phải, ẩn nhãn kỹ thuật (`Instant Engine`, `Revision #N`, `BUFFERING`), dọn thanh Now Playing lời bài hát, gom cài đặt Jam vào nút `Cài đặt phòng`.
- **Sora Mobile `v0.8.2` (`versionCode = 12`)**:
  - Build ARM64 release (`NDK 30.0.16248370`, **0 Rust/Slint errors, 0 warnings**), strip & nén tối ưu.
  - Xuất [Sora-Android-ARM64.apk](file:///E:/Spotube_released/Sora-Android-ARM64.apk): `13,959,812` bytes (`13.31 MB`), SHA-256 `132476e9753be4ddafb17097a69a43b2cdf80c77f98af163dbd825db35998e34`, cert SHA-1 `1aad3c31ea6fc6a924fa8992ce69f88fca1a3610` (khớp tuyệt đối `v0.7.0`–`v0.8.1`).
  - Gồm optimistic lock (`currentDocument.updateTime` + retry) trong `jam_client.rs`, chip trạng thái sẵn sàng trên thành viên, làm sáng pill icon `🎧` và khử lặp bài Home `Khám phá cho bạn`.

### Đơn giản hóa giao diện PC/Mobile & Optimistic Lock cho Sora Jam Mobile (`2026-12-20 12:07 (+07:00)`)

- **PC Frontend đơn giản hóa** ([frontend/index.html](frontend/index.html), [frontend/app.js](frontend/app.js), [frontend/features.js](frontend/features.js), [frontend/styles.css](frontend/styles.css)):
  - **Bỏ nút Tune (`#btn-dsp`)** ở góc dưới phải thanh player bar (vẫn giữ nút mở Audio Studio trong Settings).
  - **Ẩn nhãn kỹ thuật lộ liễu**: ẩn `#prefetch-pill` (`Instant Engine` / `Prefetching next...`), bỏ `• Revision #N` ở header phòng Jam, bỏ badge `BUFFERING`/`READY`/`QUEUED` trên chip bài tiếp theo (`Tiếp: <title>`), bỏ dãy `-0.5s -0.1s +0.0s +0.1s +0.5s` ở thanh Now Playing (chỉnh lệch lời vẫn gọn trong nút `⋯`).
  - **Làm thoáng Sora Jam**: gom `Lệch lời`, `Trễ loa` và selector `Đồng bộ` vào ngăn **`Cài đặt phòng`** (mặc định đóng, bấm mới mở).
- **Mobile cải thiện độ bền & giao diện nhỏ** ([mobile/app/src/jam_client.rs](mobile/app/src/jam_client.rs), [mobile/app/ui/jam.slint](mobile/app/ui/jam.slint), [mobile/app/src/lib.rs](mobile/app/src/lib.rs)):
  - Bổ sung `mutate_room_state_cas()` (**optimistic lock `currentDocument.updateTime` + retry 3 lần**) cho `report_sync_ready()` và `commit_sync_go()` để nhiều thành viên báo sẵn sàng đồng thời không ghi đè mất dữ liệu.
  - Thêm chip trạng thái sẵn sàng gọn nhẹ (`ready-label` / `ready-kind`: `Sẵn sàng`, `Đang tải…`, `Lỗi tải`) trên mỗi dòng thành viên khi `sync_phase == "preparing"`.
  - Làm nổi nhẹ nền/màu pill biểu cảm Jam để icon tai nghe thứ 5 (`🎧`) dễ nhìn hơn trên nền tối.
  - Khử lặp bài giữa lưới đầu và dải `Khám phá cho bạn` ở Home Mobile khi có đủ item khác nhau.
- **Kiểm chứng**: `node --check` OK; Python unit tests **38/38 OK**; Playwright Chrome chụp kiểm chứng 3 ảnh (`pc_clean_nowplaying.png`, `pc_clean_jam_collapsed.png`, `pc_clean_jam_expanded.png`) `ok: true`, `0` lỗi console/page; đã đồng bộ 4 file frontend sang `E:\Spotube\`. *(Chưa nâng version / chưa đụng `E:\Spotube_released` chờ anh duyệt phát hành bản mới.)*

### Phát hành chính thức **Sora PC v1.11.1** & **Sora Mobile v0.8.1 (`versionCode = 11`)** (`2026-12-20 01:23 (+07:00)`)

- **Sora PC `v1.11.1` (`?v=24`)**:
  - Đã nâng phiên bản tại [version.json](version.json), [frontend/app.js](frontend/app.js), [frontend/index.html](frontend/index.html), [main.py](main.py); đồng bộ toàn bộ mã nguồn sang `E:\Spotube\`.
  - Xuất [Sora_Setup.exe](file:///E:/Spotube_released/Sora_Setup.exe): `29,668,864` bytes (`28.29 MB`), SHA-256 `f3dd277431ef3a66a1b182e0c0a478eb798a9d61d99bb05296bffa4e11119d30`, kèm `version.json` & `README.md` (UTF-8 không BOM).
  - Bao gồm trọn vẹn hotfix chặn bật cửa sổ Terminal đen khi fallback HLS/AAC (`f85a348`) + **Sora Jam Ready-Barrier hai pha** (`a66c4d1`).
- **Sora Mobile `v0.8.1` (`versionCode = 11`)**:
  - Đã nâng phiên bản tại [mobile/app/Cargo.toml](mobile/app/Cargo.toml), [mobile/app/android/AndroidManifest.xml](mobile/app/android/AndroidManifest.xml), [mobile/app/ios/project.yml](mobile/app/ios/project.yml).
  - Build ARM64 release (`aarch64-linux-android --release`, `NDK 30.0.16248370`, **0 Rust errors, 0 Rust warnings**), strip & nén tối ưu.
  - Xuất [Sora-Android-ARM64.apk](file:///E:/Spotube_released/Sora-Android-ARM64.apk): `13,939,332` bytes (`13.29 MB`), SHA-256 `49a370bfad89d9ebcf90092c61612b51654dcd95552759e640a09c0473ec4f43`.
  - `apksigner verify --print-certs`: SHA-1 `1aad3c31ea6fc6a924fa8992ce69f88fca1a3610` (khớp tuyệt đối `v0.7.0`/`v0.8.0`, cài đè giữ nguyên tài khoản).
  - `aapt2 dump badging`: `package='app.soravibe.mobile'`, `versionCode='11'`, `versionName='0.8.1'`, `arm64-v8a`, `SoraMainActivity`.
  - Cập nhật [mobile_version.json](file:///E:/Spotube_released/mobile_version.json) (UTF-8 không BOM).

### Sora Jam Phase A — Ready-Barrier, Pre-warm Top-3 & Đồng Bộ Quy Mô Lớn (`2026-12-19 18:34 (+07:00)`)

- **Mục tiêu**: Giải quyết triệt để tình trạng chủ phòng phát nhạc trước trong khi thành viên đang tải rồi bị giật/seek đuổi theo, đảm bảo khả năng mở rộng mượt từ `2 → 5 → 20 → 50+` thành viên mà **không** cần sửa hay redeploy `firestore.rules` (tương thích ngược 100% với JSON phòng cũ).
- **Kiến trúc Ready-Barrier hai pha (`auto` scaling)**:
  - `≤ 6` thành viên (`strict`): chờ đủ `100%` thiết bị online tải xong (trừ máy báo `"f"` lỗi tải, tối đa `7.5s` deadline).
  - `7–15` thành viên (`quorum`): chờ `≥ 80%` thiết bị đủ điều kiện sẵn sàng.
  - `> 15` thành viên (`live`): phát ngay kèm mốc tương lai `anchorServerMs = srvNow + 1500..2000ms` và fade-in `240ms` cho người vào muộn.
- **Thay đổi chính**:
  - **PC Backend ([backend/sora_jam.py](backend/sora_jam.py), [backend/server.py](backend/server.py))**: thêm `syncPhase`, `trackEpoch` (`ep_xxxxxxxx`), `prepareDeadlineMs`, `readyMap` (`"b"|"r"|"f"`), `syncMode`, `resolvedTrackId`; `resolve_effective_sync_mode()` & `evaluate_sync_barrier()`; cửa sổ trượt **min-RTT 5 mẫu** (60s) trong `ClockSync`; auto-commit GO khi barrier đạt hoặc hết hạn; thêm endpoint `POST /api/jam/sync/ready` và `POST /api/jam/sync/mode`.
  - **PC Frontend ([frontend/app.js](frontend/app.js), [frontend/features.js](frontend/features.js), [frontend/styles.css](frontend/styles.css))**: chặn tự động skip cục bộ khi bài lỗi trong Jam (`__jamOnTrackLoadFailed`), thêm Pre-warm Top-3 hàng đợi + Standby Deck, Phase 1 tải tạm dừng & báo `"r"/"f"`, Phase 2A hẹn giờ `setTimeout` đúng `anchorServerMs`, fade-in `240ms` cho late-joiner, polling thích ứng (`350ms` preparing / `1000ms` adjusting / `1600ms` locked), selector `#jam-sync-mode-sel` (SVG chevron chuẩn Obsidian), chip trạng thái `.jam-ready-chip` (`Sẵn sàng` / `Đang tải…` / `Lỗi tải`) và nút `#btn-jam-retry-track`.
  - **Mobile ([mobile/src/jam.rs](mobile/src/jam.rs), [mobile/app/src/jam_client.rs](mobile/app/src/jam_client.rs), [mobile/app/src/lib.rs](mobile/app/src/lib.rs))**: đồng bộ byte-exact wire contract `trackEpoch: String` (`"ep_xxxxxxxx"`), `syncPhase` (gồm `"paused"`), `evaluate_sync_barrier()` (`eligible = active - failed`), `ClockSync` min-RTT 5 mẫu không cấp phát heap (giữ nguyên `Copy`), `begin_track_prepare()` / `report_sync_ready()` / `commit_sync_go()`, mute-load tạm dừng suốt pha `preparing` để tránh lọt tiếng trước giờ G, hẹn giờ `Instant` đơn điệu cho mốc tương lai `anchor_server_ms`, báo `"f"` ngay khi lỗi stream/ExoPlayer, pre-warm Top-2 hàng đợi.
- **Kiểm chứng thực tế**:
  - JS syntax: `node --check frontend/app.js` & `frontend/features.js` → `JS_SYNTAX_OK`.
  - Python unit tests ([tests/test_sora_jam_and_mood.py](tests/test_sora_jam_and_mood.py) + audio/playback/stream/cloud/mobile_google): **38/38 OK** ở cả `FAST_ANYTHING_DISABLE=0` và `=1`.
  - Rust core unit tests (`cargo test --manifest-path mobile/Cargo.toml --offline`): **49/49 OK** (`31` unit + `4` downloads + `5` lyrics_parity + `9` queue_parity).
  - Android `x86_64` debug APK (`cargo apk2 build`): biên dịch, align & sign sạch (**0 Rust errors, 0 Rust warnings**).
  - Playwright Chrome kiểm định Jam Stage thực tế (`pc_jam_sync_preparing.png`, `pc_jam_sync_retry.png`): `ok: true`, `0` console/page errors, hiển thị đầy đủ `ĐANG CHỜ MỌI NGƯỜI SẴN SÀNG (1/3)`, selector `Đồng bộ: Tự động`, 3 chip `Sẵn sàng` / `Đang tải…` / `Lỗi tải`, nút `Không tải được bài này · Thử lại`.
  - Đã đồng bộ 5 file PC cập nhật sang `E:\Spotube\` (`E_SPOTUBE_SYNC_OK`); giữ nguyên `data/`, `.venv/`, `E:\Spotube_released` (chưa nâng version chờ anh duyệt phát hành `v1.11.1` / `v0.8.1`).

### Hotfix: Chặn bật cửa sổ Terminal khi fallback HLS & sửa lỗi phát nhạc HLS/AAC (`2026-12-19 18:01 (+07:00)`)

- **Nguyên nhân gốc đã bắt trực tiếp trên `Merry Christmas Mr. Lawrence` (`1OZDaRhHHyM`)**:
  1. `iter_hls_audio()` trong `backend/audio_engine.py` gọi `subprocess.Popen(ffmpeg)` **thiếu `CREATE_NO_WINDOW` (`0x08000000`) / `STARTUPINFO(STARTF_USESHOWWINDOW, SW_HIDE)`** nên mỗi khi fallback sang HLS (`91/92/93`) Windows mở cửa sổ Windows Terminal đen giữa màn hình (`C:\Users\Hoan Thien\AppData\...\ffmpeg.EXE`).
  2. `ffmpeg.exe` kết nối HTTPS trực tiếp bị `[tls] Peer certificate failed verification` (không nhận `certifi` / `SSL_CERT_FILE`).
  3. Đoạn HLS YouTube (`91/92/93`) là MPEG-TS ADTS AAC — remux `-c:a copy -f mp4` thiếu `-bsf:a aac_adtstoasc` làm `ffmpeg` lỗi `Malformed AAC bitstream detected` sau `742` bytes.
- **Đã sửa**:
  - `backend/audio_engine.py`: thêm `_hidden_subprocess_kwargs()` (`CREATE_NO_WINDOW` + `SW_HIDE`), thêm `_parse_m3u8_media_segments()` + `_fetch_hls_segments()` tải segment bằng `self._http` (xác minh TLS chuẩn qua `certifi`/`SSL_CERT_FILE`), pipe sang `ffmpeg` ẩn kèm **`-bsf:a aac_adtstoasc`** để xuất fMP4 (`ftyp + moov + moof`) mượt, dọn thread/process sạch khi client dừng hoặc tua.
  - `backend/server.py`: trong `/api/stream/{video_id}`, nếu HLS lỗi hoặc trả `0` bytes thì tự động fallback sang **`ytm_service.find_playable_alternates`** thay vì trả `HTTP 502` ngay.
  - `tests/test_stream_and_radio.py`: thêm test `_hidden_subprocess_kwargs_and_m3u8_parser`.
- **Kiểm chứng thực tế**:
  - Python unit tests: **43/43 OK** ở cả `FAST_ANYTHING_DISABLE=0` (`3.096s`) và `=1` (`2.833s`).
  - Live `iter_hls_audio()` trên `1OZDaRhHHyM` (`Merry Christmas Mr. Lawrence`):
    - `HLS_93_LIVE_OK`: `bytes=262144`, `ftyp=True`, `moov=True`, `moof=True` (`4.75s`), **0 cửa sổ Terminal**.
    - `HLS_91_LIVE_OK`: `bytes=262144`, `ftyp=True`, `moov=True`, `moof=True` (`4.42s`), **0 cửa sổ Terminal**.
  - Đã đồng bộ `backend/audio_engine.py` & `backend/server.py` sang `E:\Spotube\backend\` (giữ nguyên `data/`, `.venv/`, `E:\Spotube_released`).

### Phát hành chính thức **Sora PC v1.11.0** & **Sora Mobile v0.8.0 (`versionCode = 10`)** (`2026-12-19 16:21 (+07:00)`)

- **Sora PC `v1.11.0`**:
  - Đồng bộ sạch 17 tệp nguồn + `mobile_bridge.py` + `mobile_google.py` (exact bytes `HEAD`, fix `ModuleNotFoundError` khi khởi chạy từ taskbar) + 3 Rust `.pyd` mới (tổng 6 file `.fast/lib/*.pyd`) sang `E:\Spotube` (không đụng `data/` cá nhân hay `.venv/`).
  - Xuất [Sora_Setup.exe](file:///E:/Spotube_released/Sora_Setup.exe): `29,661,184` bytes (`28.29 MB`), SHA-256 `dcddb562781bde4967fd8aed714b5fde8d486758d1cbab81271343a4a52c0d47`, kèm [version.json](file:///E:/Spotube_released/version.json) & `README.md` (UTF-8 không BOM).
  - Kiểm chứng live: `E:\Spotube\Sora.exe` boot sạch (`ALIVE=True`, `/api/health` trả `"version":"1.11.0"`, `"ok":true`); `RADWIMPS - Your Name` 4/4 OK; 6/6 stream matrix OK; Python unit tests 42/42 OK.
- **Sora Mobile `v0.8.0` (`versionCode = 10`)**:
  - Đồng bộ thêm `mobile/app/ios/project.yml` (`MARKETING_VERSION: 0.8.0`, `CURRENT_PROJECT_VERSION: 10`).
  - Build ARM64 release (`aarch64-linux-android --release`, `NDK 30.0.16248370`, tái dùng cache Skia `0.157.0`), **0 Rust errors, 0 Rust warnings** (`5m 05s`).
  - Xuất [Sora-Android-ARM64.apk](file:///E:/Spotube_released/Sora-Android-ARM64.apk): `15,950,468` bytes (`15.21 MB`), SHA-256 `7d050ea22cd36cc2c6ec96d7fcdeac6a12c801e9fed126b17a6c02bceb4e8858`.
  - `apksigner verify --print-certs`: SHA-1 `1aad3c31ea6fc6a924fa8992ce69f88fca1a3610` (khớp chứng chỉ `v0.7.0`, cài đè giữ nguyên đăng nhập Google & khách `User-0000X`).
  - `aapt2 dump badging`: `package='app.soravibe.mobile'`, `versionCode='10'`, `versionName='0.8.0'`, `minSdkVersion:'26'`, `targetSdkVersion:'35'`, `arm64-v8a`, `RECORD_AUDIO`, `FOREGROUND_SERVICE_MICROPHONE`, `launchable-activity='app.soravibe.mobile.SoraMainActivity'`.
  - Cập nhật [mobile_version.json](file:///E:/Spotube_released/mobile_version.json) (UTF-8 không BOM).

### **Sora PC v1.11.0** & **Sora Mobile v0.8.0 (`versionCode = 10`)** — Mở khóa load bài hát & nâng cấp Queue/Radio thông minh (`2026-12-19 13:23 (+07:00)`)

- **Nâng phiên bản (theo duyệt của anh: `"cứ nâng phiên bản đi em"`)**:
  - PC: [version.json](version.json) `"1.11.0"`, [frontend/app.js](frontend/app.js) `appVersion: "1.11.0"`, cache-bust `?v=23` ([frontend/index.html](frontend/index.html), [main.py](main.py)).
  - Mobile: [mobile/app/Cargo.toml](mobile/app/Cargo.toml) `version = "0.8.0"`, [mobile/app/android/AndroidManifest.xml](mobile/app/android/AndroidManifest.xml) `android:versionCode="10"`, `android:versionName="0.8.0"`.
  - Lưu ý: đã nâng version trên nhánh dev `nguyenhoanthien555-collab/Spotube`; **chưa** chạy `build_release_exe.py` / ARM64 release push sang `E:\Spotube_released` (giữ nguyên repo phát hành, chưa đụng `firestore.rules`, `data/`, `backend/mobile_bridge.py`, `tests/test_mobile_bridge.py`, `marketintel.db*`).
- **Sửa triệt để lỗi không load được bài hát**:
  - **Chẩn đoán live nguyên nhân gốc**:
    - PC `yt-dlp 2026.11.23`: 9/9 client ẩn danh dính `Sign in to confirm you're not a bot` trên *Lạc Trôi* (`Llw9Q6akRo4`) và *Die With A Smile* (`kPa7bsKwL-c`); cookies đơn lẻ thiếu JS runtime bị `Requested format is not available`; `cookies` + `js_runtimes: {"node": {}}` + `remote_components: ["ejs:github"]` + `player_client: None` mở khóa đủ `249/250/140/251/18` đều vượt tường `1 MB` PO-Token với **HTTP `206`**.
    - Mobile InnerTube: 5/5 client cũ thất bại trên bài bị bot-check (`TVHTML5_SIMPLY_EMBEDDED_PLAYER` chết, `ANDROID_MUSIC` thiếu auth header).
  - **PC (`backend/audio_engine.py`, `backend/server.py`, `frontend/app.js`)**:
    - Tự phát hiện JS runtime (`deno`/`node`/`bun`) + `remote_components: ["ejs:github"]`, fallback **temp Netscape cookiefile** (`0600`, xóa ngay trong `finally`, chỉ chạy khi client ẩn danh lỗi bot-check/auth, dính sticky `15 phút` để bài kế phát nhanh `~5s`).
    - Probe xác nhận **byte `1 MB` PO-Token** trước khi trả `StreamInfo`; giữ nguyên `int(info.get("filesize") or 0)` (không dùng `filesize_approx`); hỗ trợ **HLS `m3u8_native` remux `-c:a copy`** qua `ffmpeg` nếu có sẵn (không bắt buộc cài mới); thêm **negative cache `30 phút`** (`_bad_streams`).
    - Fallback sang **bản audio `ytm` tương đương** (`find_playable_alternates`: khớp title + artist + `|Δduration| <= 12s`, header `X-Sora-Fallback-Id`) khi MV gốc chết hoàn toàn.
    - Nâng ngưỡng dừng `consecutiveErrors` từ `3` → `5`.
  - **Mobile (`mobile/app/src/stream_resolver.rs`, `youtube.rs`, `lib.rs`)**:
    - Thay `TVHTML5_SIMPLY_EMBEDDED_PLAYER` bằng `MWEB` & `TVHTML5`; gửi auth headers (`Cookie` + `SAPISIDHASH`) ở fallback tier khi đã đăng nhập; thêm `BAD_CACHE` (`30m`).
    - Thêm `resolve_with_fallback`: **InnerTube (anon → auth)** → **bản audio tương đương (`find_playable_alternates`)** → **PC Bridge `/api/stream/{id}`** khi kết nối Sora PC.
- **Nâng cấp chất lượng gợi ý Queue / Radio**:
  - **PC (`backend/ytm_service.py`, `backend/server.py`, `frontend/app.js`, `frontend/index.html`, `frontend/styles.css`)**:
    - Gọi `get_watch_playlist(..., radio=True)`; lọc rác (`karaoke`, `instrumental`, `nonstop`, `liên khúc`, `1 hour`/`1 giờ`, `podcast`, `reaction`, `teaser`, `trailer`, `shorts`, `speed up`/`slowed`/`nightcore` trừ khi seed có cùng style), lọc thời lượng `75s–600s`.
    - Khử trùng theo **tên bài chuẩn hóa**, giới hạn `<= 2` bài/nghệ sĩ khác, bỏ qua search nghệ sĩ chung chung, loại `bad_ids`, hạ ưu tiên bài **skip sớm (`< 25s`)** từ `stats_service`.
    - Sửa lỗi drift cascade trong `ensureEndlessRadio` (dùng **bài đang phát / `radioSeedTrack`**, KHÔNG dùng bài cuối hàng đợi) và luôn gọi `mode=hybrid`.
    - Thêm nút **`Gợi ý lại`** trong `Up Next Queue` (tách tiêu đề 2 hàng gọn gàng, 3 nút `nowrap`: `Gợi ý lại` · `+ Radio` · `Xóa sạch`).
  - **Mobile (`mobile/src/mood_flow.rs`, `mobile/app/src/lib.rs`)**:
    - Thêm `fold_ascii`, `normalize_radio_title_key`, `is_junk_radio_track`, `filter_and_rank_radio` (+ áp dụng vào `select_jam_radio_tracks` trong Jam `+ Radio`).
    - Sửa `Next::ExtendRadio` thôi lấy bài ngẫu nhiên từ `self.home()` cho các bài online YouTube — tự gọi `request_search_radio` nền khi còn `<= 2` bài phía trước, có lọc rác + dedup + `early_skipped_ids` + `bad_ids`.
- **Kiểm chứng thực tế**:
  - **Python unittest**: `42/42 OK` cả chế độ `FAST_ANYTHING_DISABLE=0` lẫn `FAST_ANYTHING_DISABLE=1` (`tests/test_stream_and_radio.py` mới: 6 test).
  - **Rust core (`mobile/Cargo.toml --offline`)**: `47/47 passed` (29 unit + 4 downloads + 5 lyrics_parity + 9 queue_parity).
  - **Live 6-track PC stream matrix (`AudioEngine.resolve_stream`, probe 1 MB PO-Token)**: **6/6 PASS** (`Lạc Trôi` `auth:default m4a 129k`, `Die With A Smile` `auth:android_music m4a 129k`, `Never Gonna Give You Up` `android mp4 128k`, `Idol` `auth:default webm 124k`, `Nơi Này Có Anh` `auth:default mp4 128k 5.18s`, `Until I Found You` `auth:default webm 67k 4.91s`).
  - **PC Playwright live (`channel="chrome"`)**: `PC_QUEUE_REROLL_COUNT=19`, `console_errors=0`, `page_errors=0`; đã tự soi ảnh [pc_1440_queue_smart_radio.png](file:///C:/Users/Hoan%20Thien/.gemini/antigravity-cli/brain/53742d11-ab29-4d78-ac09-a3d0a2dc8613/verify_final/pc_1440_queue_smart_radio.png) sau khi sửa tiêu đề 2 hàng (100% single-line, lời Việt chuẩn, 18 gợi ý sạch không rác).
  - **Android `x86_64` APK build `v0.8.0` (`versionCode = 10`)**: **0 Rust errors, 0 Rust warnings**, aligned & signed thành công tại `E:\sora_cargo_target\debug\apk\sora-mobile.apk` (tái dùng bản Skia Android x86_64 có sẵn).

  - **Bổ sung hotfix từ test thực tế `RADWIMPS - Your Name`**: đưa `android_music` lên ngay sau `default`, bổ sung `m3u8_native` (`91/92/93`) vào `candidates` làm fallback HLS thật khi `https` adaptive trả `403`, kiểm tra `direct_audio[:6]`, và retry khi đứt kết nối `ConnectionResetError(10054)` trong `iter_range_windows`. Kết quả đo live 4/4 bài (`Itomori high school`, `First view of tokyo`, `Cafe at last`, `Unusual changes of two`): **4/4 OK (`5.20s–10.51s`, `ftypdash` thật)**; đồng bộ mã nguồn PC `v1.11.0` sang `E:\Spotube` (giữ nguyên `data/`, `.venv/`, `E:\Spotube_released`).

### Đợt nâng cấp toàn diện PC & Mobile: Velvet Editorial, Avatar tùy chỉnh, Back in-app, Voice Mic, Jam Radio/Clear, Kick đa thiết bị & `fast-anything` (`2026-12-19 12:29 (+07:00)`)

- **Phiên bản (GIỮ NGUYÊN theo `AGENTS.md` / `RELEASE_RULES.md`, chưa nâng version / chưa push `E:\Spotube_released`)**: Sora PC `v1.10.0`, Sora Mobile `v0.7.0` (`versionCode = 9`). Mọi thay đổi được đẩy lên nhánh dev `nguyenhoanthien555-collab/Spotube` chờ anh kiểm tra & duyệt phát hành.
- **Trạng thái hiện tại (Current State)**:
  - **Sora PC & Backend**:
    - Thiết kế lại Home & Sora Jam theo phong cách **Velvet Editorial** (`Lora` font cho tiếng Việt sắc nét, loại bỏ lời chào theo giờ `"Chào buổi tối"`, gộp strip `"Nghe gần đây"` không trùng lặp, popup/modal `--bg-elevated`, toast dời xuống đáy trên player bar, bỏ `filter: hue-rotate()` và `backdrop-filter` kép, thêm `content-visibility: auto`, animation `viewEnter`/`popIn`/`voicePulse`).
    - **Custom Profile Picture**: thêm `profileAvatar` (`128×128` JPEG data URI `<= 15,500` ký tự) đồng bộ PC ↔ Mobile qua `POST /api/cloud/profile`, hiển thị ở Tài khoản/Cài đặt/Header/Jam Lobby/Voice/Members/Chat.
    - **Quyền Micro WebView2 (`main.py`) & `jam_voice.js`**: tự động cấp quyền microphone cục bộ (`SavesInProfile=True`), phát hiện trạng thái qua `permissions.query`, hiển thị lỗi cụ thể kèm nút `Thử lại` / `Mở Cài đặt Micro`.
    - **Sora Jam (`backend/sora_jam.py`, `frontend/features.js`)**: nút **`+ Radio`** (5–10 bài cá nhân hóa theo gu người bấm, khóa theo `canAddQueue`), nút **`Xóa sạch`** (`canEditQueue`) + nút `×` xóa từng bài; **kick phiên thiết bị cũ khi cùng tài khoản vào phòng** (`memberSessions` + `client_session_id` + `kickedReason: "superseded"`, chống lỗi ghost state `"Bạn chưa vào phòng"`); gom nhóm tin nhắn chat liên tiếp.
    - **Tăng tốc `fast-anything`**: tăng thêm 3 Rust port (`clean_track_title`, `parse_json3_events`, `primary_artist`) giữ nguyên Python fallback (`FAST_ANYTHING_DISABLE=1`); benchmark `bench_workload.py`: **`1.98s` → `954ms` (`2.1×` end-to-end, `2.2×` CPU time `1.69s → 734ms`)**.
  - **Sora Mobile (`mobile/`, `mobile/app/`)**:
    - **Chặn thoát app khi vuốt/bấm Back (`SoraMainActivity.java`, `back_bridge.rs`, `sora.slint`, `lib.rs`)**: bắt `OnBackInvokedCallback` + `onBackPressed` chuyển vào `handle-back()` trong Slint; đã kiểm chứng thực tế trên Android 15 (từ Settings và Account bấm Back đều giữ `SoraMainActivity`).
    - **Avatar tùy chỉnh (`PickAvatarActivity.java`, `pick_avatar.rs`, `account.slint`)**: chọn ảnh, xử lý EXIF orientation, crop vuông `128×128` JPEG và đồng bộ qua Sora Cloud.
    - **Quyền Micro Android 15 (`SoraVoiceEngine.java`, `voice.rs`)**: gắn Activity đúng từ `SoraMainActivity.getCurrentActivity()`, thêm `openAppSettings()` và nút khôi phục khi bị từ chối quyền.
    - **UI/UX Jam & Controls (`controls.slint`, `jam.slint`, `sora.slint`)**: sửa nút `IconButton` hết bị kéo dài khi bấm; bỏ lời chào theo giờ (hiển thị `"Sora"`); thiết kế lại **Chat** kiểu Velvet Editorial (không còn màu tím Discord, tin nhắn gom nhóm gọn đẹp); căn chỉnh lại **Thành viên** & **Role**; thêm **`+ Radio`**, **`Xóa sạch`**, `×` từng bài; thêm cử chỉ vuốt xuống/ngang trên bìa Now Playing.
    - **Sửa lỗi thực tế sau khi soi ảnh Android 15**:
      1. Hàng đợi chung: bỏ `alignment: start;` gây nút **`×`** nằm giữa dòng thay vì sát mép phải.
      2. Hộp thoại Tạo/Sửa Role: chuyển nền sang màu đặc `#13161e` (hết xuyên chữ nền), siết padding/swatch `30px` và căn `y` phía trên mini-player để nút **`Hủy` / `Lưu role`** hiện trọn vẹn.
- **Tài liệu quy trình đa agent đã lưu**:
  - `C:\Users\Hoan Thien\.agents\skills\swarm-verify-plan-build-verify\SKILL.md`
  - `C:\Users\Hoan Thien\.gemini\config\skills\swarm-verify-plan-build-verify\SKILL.md`
  - Cập nhật `C:\Users\Hoan Thien\.gemini\GEMINI.md` và `C:\Users\Hoan Thien\.codex\AGENTS.md`.
- **Kết quả kiểm thử & bằng chứng thực nghiệm**:
  - Python unittest (`FAST_ANYTHING_DISABLE=0`): **36/36 OK** (`4.578s`).
  - Python unittest (`FAST_ANYTHING_DISABLE=1`): **36/36 OK** (`4.896s`).
  - `node --check frontend\app.js; frontend\features.js; frontend\jam_voice.js`: exit `0`.
  - `cargo test --manifest-path mobile/Cargo.toml --offline`: **46/46 passed** (28 unit + 4 downloads + 5 lyrics_parity + 9 queue_parity).
  - `cargo check --manifest-path mobile/app/Cargo.toml --bin sora-mobile --offline`: **0 errors, 0 warnings** (`1m 09s`).
  - `javac -Xlint:deprecation`: **10/10 OK** (4 cảnh báo deprecation có sẵn).
  - `cargo apk2 build --manifest-path mobile/app/Cargo.toml --target x86_64-linux-android --lib`: **0 Rust errors, 0 Rust warnings**; APK debug ký & căn chỉnh thành công (tái dùng bản Skia Android x86_64 có sẵn trong `E:\sora_cargo_target`).
  - **PC Playwright live (`channel="msedge"`)**: **0 console errors, 0 page errors**, đã soi 8 ảnh (`pc_1440_home.png`, `pc_1280_home.png`, `pc_1440_nowplaying.png`, `pc_1440_settings.png`, `pc_1440_jam_lobby.png`, `pc_1440_jam_room.png`, `pc_1280_jam_room.png`, `pc_1440_jam_members.png`).
  - **Android 15 `Yuna_API35` live**: kiểm chứng Back từ Settings/Account giữ `SoraMainActivity`, tạo phòng live `TBWN87` (`64–79ms`) và `B893V9` (`66–68ms`), gửi 2 tin nhắn gom nhóm, bấm `+ Radio` thêm thật **8 bài** theo gu vào hàng đợi chung, kích hoạt `Vào thoại` (hiện icon micro xanh Android 15 trên thanh trạng thái), **0 lỗi `AndroidRuntime:E`**, và chụp kiểm chứng lại cả 2 bản sửa (`mob_reverify_queue.png`, `mob_reverify_role_editor.png`).
- **Hạn chế / ghi chú kỹ thuật còn tồn đọng**:
  - Link `sora-mobile.exe` desktop trên Windows GNU gặp lỗi `nanosleep64` của `libaws_lc_sys` ở target `cdylib` (không phải lỗi mã nguồn); target Android `x86_64-linux-android` đã build, cài đặt và kiểm chứng live hoàn chỉnh.
  - Không đụng `firestore.rules`, `backend/mobile_bridge.py`, `tests/test_mobile_bridge.py`, `data/**`, `marketintel.db*`, và `E:\Spotube_released`.

### Phát hành chính thức **Sora PC v1.10.0** & **Sora Mobile v0.7.0 (`versionCode = 9`)** (`2026-12-15 07:41 (+07:00)`)

- **Sora PC `v1.10.0`**:
  - Đồng bộ mã nguồn sạch sang `E:\Spotube` (không đụng `data/` cá nhân hay `.venv/`), nâng `version.json` & `frontend/app.js` lên `"1.10.0"`, cache-bust `?v=22` (`frontend/index.html`, `main.py`).
  - Kiểm thử trên `E:\Spotube`: `tests/test_sora_jam_and_mood.py` **10/10 OK** (`0.935s`), `backend.lyrics_service` cả Rust `.fast` và Python fallback (`FAST_ANYTHING_DISABLE=1`) đều pass, smoke check `PYTHONNOUSERSITE=1` import OK.
  - Xuất [Sora_Setup.exe](file:///E:/Spotube_released/Sora_Setup.exe): `26,031,616` bytes (`24.83 MB`), SHA-256 `5b18bb4483b9d512faef996e8665b8dd6fb075cf5367586bfc62196d685ee337`, kèm [version.json](file:///E:/Spotube_released/version.json) & `README.md`.
- **Sora Mobile `v0.7.0` (`versionCode = 9`)**:
  - Cập nhật `mobile/app/Cargo.toml` (`version = "0.7.0"`), `mobile/app/Cargo.lock`, và `mobile/app/android/AndroidManifest.xml` (`android:versionCode="9"`, `android:versionName="0.7.0"`).
  - Build ARM64 release (`aarch64-linux-android --release`, `NDK 30.0.16248370`, Skia cache `E:\sora_skia_cache\0.157.0`), **0 Rust warnings/errors**.
  - Xuất [Sora-Android-ARM64.apk](file:///E:/Spotube_released/Sora-Android-ARM64.apk): `15,708,804` bytes, SHA-256 `882ce049d2bb36b1254fd1ac4a5a74eb16a60e9186ceb996d75ca107cd359759`.
  - `apksigner verify --print-certs`: SHA-1 `1aad3c31ea6fc6a924fa8992ce69f88fca1a3610` (khớp chứng chỉ `v0.6.0`, cài đè giữ nguyên đăng nhập Google & khách `User-0000X`).
  - `aapt2 dump badging`: `package='app.soravibe.mobile'`, `versionCode='9'`, `versionName='0.7.0'`, `minSdkVersion:'26'`, `targetSdkVersion:'35'`, `arm64-v8a`, quyền `RECORD_AUDIO` & `FOREGROUND_SERVICE_MICROPHONE`.
  - Cập nhật [mobile_version.json](file:///E:/Spotube_released/mobile_version.json) (UTF-8 không BOM).
- **Tính năng mới phát hành trong bản này**:
  - **Đồng bộ Sora Jam `< 40ms` (PC ↔ Mobile)**: Firestore `:batchGet` microsecond clock sync (`jitter 3ms`), bù anchor write-lag, PLL `250ms` giữ cao độ (`0.94x–1.06x`), `MediaPlayer.SEEK_CLOSEST` trên Android, pre-warm stream + lyrics & nút **`Trễ loa ±25ms`** riêng từng thiết bị.
  - **Chat chữ phòng thời gian thực**: tab `Chat` (badge đếm tin chưa đọc, giữ nguyên cuộn/focus) với tên/nhãn/màu Role kiểu Discord, nền tảng `pc`/`mobile`, giờ gửi `HH:MM`, tác giả hoặc Chủ phòng có quyền xóa.
  - **Voice Chat WebRTC Opus xuyên nền tảng (PC ↔ Mobile)**: lưới P2P STUN + Complete-ICE (`≤ 1.5s`), lọc ồn/vọng phần cứng, WebAudio VAD `120ms` làm sáng vòng xanh khi nói, nút `Mic` / `Loa` / `Giảm nhạc` (tự hạ nhạc nền về `45%`) và slider âm lượng `0–150%`.

### Chat Chữ Phòng & Voice Chat WebRTC Xuyên Nền Tảng PC ↔ Mobile trong Sora Jam (`2026-12-15 07:24 (+07:00)`)

- **Phiên bản (GIỮ NGUYÊN theo `AGENTS.md` / `RELEASE_RULES.md`, chưa nâng version / chưa push `E:\Spotube_released`)**: Sora PC `v1.9.0`, Sora Mobile `v0.6.0` (`versionCode = 8`). Mọi thay đổi được đẩy lên nhánh dev `nguyenhoanthien555-collab/Spotube` chờ anh kiểm tra & duyệt phát hành (`PC v1.10.0` / `Mobile v0.7.0`).
- **Firestore Security Rules đã triển khai trực tiếp lên `sora-vibe-cloud` (`firestore.rules`)**:
  - Mở rộng 3 subcollection dưới `/jam_rooms/{roomCode}` với kiểm tra schema nghiêm ngặt: `/messages/{msgId}` (`allow update: false`, tác giả hoặc Chủ phòng được xóa), `/voice_peers/{peerUid}` (hồ sơ kênh thoại tự quản lý + rejoin an toàn), `/voice_signals/{signalId}` (`{fromUid}__{toUid}`, `offer` / `answer`, `sdp <= 25,000` ký tự, thành viên đọc/ghi, hai đầu hoặc Chủ phòng dọn dẹp).
- **PC Chat Chữ & WebRTC Voice Mesh (`backend/sora_jam.py`, `backend/server.py`, `main.py`, `frontend/jam_voice.js`, `frontend/features.js`, `frontend/styles.css`, `frontend/index.html`)**:
  - Backend thêm API `/api/jam/chat`, `/api/jam/chat/delete`, `/api/jam/voice/join`, `/api/jam/voice/state`, `/api/jam/voice/leave`, `/api/jam/voice/signal`, `/api/jam/voice/poll` cùng cache nhắn `1.5s` / voice peer `2s` (TTL `45s`, heartbeat `10s`) và tự dọn signaling khi rời phòng.
  - WebView2 (`main.py`) tự động cấp quyền Microphone cho `http://127.0.0.1` / `http://localhost`.
  - Frontend `SoraJamVoice` (`frontend/jam_voice.js`): lưới P2P WebRTC Opus (`echoCancellation`, `noiseSuppression`, `autoGainControl`, Complete-ICE `≤ 1.5s`, tie-break offerer theo `myUid < peer.uid`), WebAudio VAD `120ms` làm sáng vòng xanh khi nói, slider âm lượng `0–150%`, tự giảm nhạc nền `45%` (`Giảm nhạc`), hai tab **`Chat phòng | Thành viên`** có badge đếm tin chưa đọc & giữ nguyên focus khi poll `1s`.
- **Mobile Chat Chữ & Headless WebRTC Voice Engine (`mobile/src/jam.rs`, `mobile/app/src/jam_client.rs`, `mobile/app/android/.../SoraVoiceEngine.java`, `SoraPlaybackService.java`, `AndroidManifest.xml`, `mobile/app/src/voice.rs`, `mobile/app/src/lib.rs`, `mobile/app/ui/jam.slint`, `sora.slint`, `icons/mic.svg`)**:
  - `SoraVoiceEngine.java` dùng WebView ẩn `1×1px` (`alpha = 0`) chạy cùng giao thức STUN / Complete-ICE / Opus / VAD 1-1 với PC, tự động định tuyến loa ngoài hoặc tai nghe Bluetooth/dây, xin quyền runtime `RECORD_AUDIO`, và bảo vệ `FOREGROUND_SERVICE_TYPE_MICROPHONE` trong `SoraPlaybackService.java` trên Android 14/15.
  - Cầu nối JNI `mobile/app/src/voice.rs` + worker `spawn_jam_worker` đồng bộ chat (`1.5s`) và signaling voice (`~1s`), kèm auto-ducking nhạc `45%` không ghi đè `settings.volume` và tự thoát kênh thoại khi bị mời/rời phòng.
  - Giao diện Mobile `jam.slint`: thanh **Kênh thoại phòng** gọn gàng phía trên dải **4 tab `Chat` (badge chưa đọc) | `Hàng đợi` | `Thành viên` | `Role`** với tin nhắn màu role kiểu Discord.
- **Kiểm chứng thực tế**:
  - `node --check frontend/jam_voice.js` & `frontend/features.js`: exit `0`; `py_compile main.py backend/sora_jam.py backend/server.py`: exit `0`.
  - `tests/test_sora_jam_and_mood.py`: **10/10 OK** (`1.418s`), gồm vòng đời 2 khách & các route `/api/jam/chat`, `/api/jam/voice/*`.
  - `cargo test --manifest-path mobile\Cargo.toml --target-dir E:\sora_cargo_target`: **44/44 OK (0 warnings)**; `cargo check --manifest-path mobile\app\Cargo.toml --tests`: **0 warnings/errors**.
  - Live Firestore `sora-vibe-cloud` (`JA6U9Y`): verified HTTP 200 cho `/messages` (gửi/đọc/xóa) + `/voice_peers` + `/voice_signals` (`offer`/`answer` & dọn sạch sau thoát).
  - Playwright Chrome PC loopback (`v18_pc_jam_chat_voice.png`): `SoraJamVoice.inVoice=true`, slider `125%`, chat + peer vòng xanh đang nói, `0` lỗi console/page.
  - Build `x86_64` APK: **0 Rust warnings/errors**; kiểm thử trực tiếp trên `Yuna_API35` (`v18_mob_jam_chat_voice.png`, phòng live `5L3DCQ`): gửi tin nhắn thật, chạm `Vào thoại` kích hoạt micro Android 15 (chấm xanh trạng thái), **0 lỗi `logcat`**.

### Tối ưu đồng bộ Sora Jam `< 40ms` (Microsecond Clock, 250ms PLL, `SEEK_CLOSEST` & Trễ loa) (`2026-12-15 02:42 (+07:00)`)

- **Phiên bản (GIỮ NGUYÊN theo `AGENTS.md`, chưa nâng version / chưa push `E:\Spotube_released`)**: Sora PC `v1.9.0`, Sora Mobile `v0.6.0` (`versionCode = 8`). Mọi thay đổi được đẩy lên nhánh dev `nguyenhoanthien555-collab/Spotube` chờ anh test & duyệt phát hành (`PC v1.9.1` / `Mobile v0.6.1`).
- **Xử lý triệt để 7 nguyên nhân gây trễ / lệch nhịp giữa PC ↔ Mobile**:
  1. **Đồng hồ chính xác tới từng microsecond (`backend/sora_jam.py`, `mobile/src/jam.rs`, `mobile/app/src/jam_client.rs`)**: Chuyển `calibrate_clock` (4 mẫu lấy RTT thấp nhất) và `get_state` / `fetch_room_state_fast` sang Firestore `:batchGet` lấy `readTime` chuẩn microsecond; khóa cờ `precise = true` chống HTTP `Date` (làm tròn giây ±999ms) ghi đè ngược vào offset. Kết quả đo live với `sora-vibe-cloud`: **jitter giảm từ ~1,000ms xuống còn `3ms`** across 6 poll liên tiếp (`RTT ~55–71ms`).
  2. **Bù độ trễ ghi Firebase (anchor write-lag)**: Chụp mốc thời gian trước `_mutate_room` (`captured_local_ms` trên PC & Mobile) và cộng bù `write_lag_ms` đúng vào `anchorPositionMs` lúc đóng dấu `anchorServerMs`.
  3. **PLL 250ms siêu mượt giữ nguyên cao độ (`frontend/features.js`, `mobile/app/src/lib.rs`)**: Siết vùng dung sai từ `300ms` xuống **`≤ 40ms`**, dải chỉnh tốc độ mượt **`40–900ms`** tỷ lệ thuận **`0.94x..1.06x`** (bật `preservesPitch` trên PC) chạy mỗi **`250ms`** cục bộ; rút chu kỳ poll khi đang phát xuống **`1000ms`** và cache danh sách thành viên `5s` để mỗi nhịp poll chỉ tốn **1 HTTP POST duy nhất**.
  4. **Seek chính xác tới frame trên Android (`SoraAudioPlayer.java`)**: Nâng cấp `MediaPlayer.seekTo` từ `SEEK_CLOSEST_SYNC` (nhảy theo keyframe cách `0.5–2s`) sang **`MediaPlayer.SEEK_CLOSEST`** (API 26+).
  5. **Sửa kẹt loading quay mãi `00:00` + bỏ lỡ đổi bài cục bộ (`frontend/features.js`, `frontend/app.js`, `mobile/app/src/lib.rs`)**: Khắc phục lỗi deck PC chưa nạp `src` bị bỏ qua `loadAndPlay`, thêm pre-warm `/api/prefetch` + `fetchLyricsFor` ngay khi nhận bài, thêm hook `__jamOnLocalTrackChange` khi chọn bài từ Home/Search, thay cờ boolean `jam_suppress_broadcast` bằng cửa sổ chống echo theo thời gian `jam_suppress_broadcast_until` + reset cooldown ngay khi `Update::Playing` vừa mở luồng xong (`just_opened`).
  6. **Nút `Trễ loa` riêng từng máy (`±25ms`, `-500..+500ms`)**: Thêm stepper gọn ngay cạnh `Lệch lời` trên PC (`localStorage`) và Mobile (`jam_audio_offset.txt`) để người dùng cân chỉnh tức thì phần cứng Bluetooth / loa ngoài mà không ảnh hưởng người khác.
- **Kiểm chứng thực tế**:
  - `node --check frontend/app.js` & `frontend/features.js`: exit `0`.
  - `E:\Spotube\.venv\Scripts\python.exe -m unittest tests.test_sora_jam_and_mood -v`: **9/9 OK** (`0.784s`), gồm kiểm thử `:batchGet`, khóa `precise`, PLL tỷ lệ `40ms / 900ms` và vô hiệu hóa member cache khi xóa role.
  - `cargo test --manifest-path mobile\Cargo.toml --target-dir E:\sora_cargo_target`: **43/43 OK (0 warnings)**.
  - Live benchmark Firestore `:batchGet`: `precise=True`, `clockOffsetMs=122`, `Offset jitter = 3ms`.
  - Build Android `x86_64` debug APK: **0 Rust warnings / 0 errors**, `SoraAudioPlayer.java` (`SEEK_CLOSEST`) biên dịch sạch.
  - Playwright PC (`v17_pc_jam_precision_sync.png`): tự nạp deck rỗng sang `39.54s` (`Khớp 34ms • RTT 42ms`, `echoPosts=0`), tự kéo lệch `-350ms` + `+25ms Trễ loa` về **`Khớp 54ms`** mượt mà không giật.
  - Emulator `Yuna_API35` (`v17_mob_jam_precision_sync.png`, `v17_mob_jam_playing_sync.png`): tạo phòng live `WUA8YN`, phát nhạc `MediaSession PLAYING`, `Trễ loa +25ms`, badge xanh `54ms`, **0 lỗi logcat**.

### Phát hành chính thức **Sora PC v1.9.0** & **Sora Mobile v0.6.0 (`versionCode = 8`)** (`2026-12-15 01:30 (+07:00)`)

- **Sora PC `v1.9.0`**:
  - Đồng bộ mã nguồn sạch sang `E:\Spotube` (không đụng `data/state.json`), kiểm thử `tests/test_sora_jam_and_mood.py` (**9/9 OK**), `backend.lyrics_service` (`FAST_ANYTHING` & Python fallback đều pass).
  - Xuất [Sora_Setup.exe](file:///E:/Spotube_released/Sora_Setup.exe): `26,016,256` bytes, SHA-256 `b21c5e4b79c40533c1fe1779c0509a9c899374a1c50185156251129ca5ae0642`.
  - Cập nhật `version.json` (`1.9.0`, cache-bust `?v=21` trên `frontend/index.html` & `main.py`).
- **Sora Mobile `v0.6.0` (`versionCode = 8`)**:
  - Build ARM64 release (`aarch64-linux-android --release`, `NDK 30.0.16248370`, Skia cache `E:\sora_skia_cache\0.157.0`), **0 Rust warnings/errors**.
  - Xuất [Sora-Android-ARM64.apk](file:///E:/Spotube_released/Sora-Android-ARM64.apk): `15,516,292` bytes, SHA-256 `0a4aa8470d8ea942c86aaa7d67eed4fb815a89c29d96774e45dfe7616aff1066`.
  - `apksigner verify --print-certs`: SHA-1 `1aad3c31ea6fc6a924fa8992ce69f88fca1a3610` (khớp chứng chỉ `v0.5.0`, cài đè giữ nguyên đăng nhập Google & khách `User-0000X`).
  - `aapt2 dump badging`: `package='app.soravibe.mobile'`, `versionCode='8'`, `versionName='0.6.0'`, `minSdkVersion:'26'`, `targetSdkVersion:'35'`, `arm64-v8a`; `llvm-nm -u`: **0** ký hiệu `hash_memory` thiếu.
  - Cập nhật [mobile_version.json](file:///E:/Spotube_released/mobile_version.json) (UTF-8 không BOM).
- **Tổng hợp tính năng chính của bản phát hành**:
  - **Sora Jam**: phòng nghe nhạc chung PC ↔ Mobile đồng bộ `< 300ms` qua Firebase (`sora-vibe-cloud`), **không cần đăng nhập** (tự cấp tên tuần tự `User-00000`…), Role tùy chỉnh kiểu Discord (`12` màu, `4` quyền), hàng đợi chung, chỉnh lệch lời phòng & reaction bay nổi.
  - **Sora Mood Flow + Taste Picker**: `6` luồng tâm trạng 1 chạm (`Ngủ sâu` tự hẹn giờ `30p`) kết hợp lịch sử nghe thật + `9` thể loại & thanh `Quen thuộc ↔ Khám phá` đồng bộ 2 chiều.
  - **UI/UX Hub New Look & Tối ưu sâu**: đồng bộ bảng màu Obsidian/Velvet trên PC, Lobby 1 khung thoáng gọn trên Mobile, icon Tai nghe + Sóng âm riêng thay cho `∞`, Micro-Pill thông báo gọn trên đỉnh tự tắt sau `1.6s`, `0` cảnh báo Rust, tự làm mới stream khi dừng `≥ 25 phút`, phân tích & dọn cache trực quan.

### Đổi mới toàn diện UI/UX Hub (PC + Mobile), Icon Jam riêng & Dynamic Micro-Pill (`2026-12-15 01:13 (+07:00)`)

- **Đồng bộ bảng màu Sora PC (`frontend/styles.css`, `frontend/features.js`)**: Gỡ nền gradient cầu vồng/xanh neon trên Mood Flow, Taste Picker, Sora Jam Lobby & Room; đồng nhất hoàn toàn theo palette Obsidian/Velvet gốc của app (`var(--bg-canvas)`, `var(--bg-surface)`, viền `var(--border-hairline)`/`--border-strong`), thẻ Mood Flow đồng bộ `3px` viền nhấn trái + chấm màu tinh tế giống bản Mobile.
- **Sora Jam Hub 1 khung gọn & thoáng (`mobile/app/ui/jam.slint`, `frontend/features.js`)**: Gỡ bố cục 3 hộp cồng kềnh; thay bằng hero tối giản (`Nghe chung cùng bạn bè`, chip `User-0000X · Đổi tên` bấm để mở ô biệt danh tại chỗ) + 1 card trung tâm chia 2 tab **`Vào bằng mã` | `Tạo phòng mới`**; làm gọn Active Room (bỏ hộp đen lồng bên trong, bỏ badge ping trùng lặp, gộp chip Role + người + chỉnh lệch lời, dãy reaction trong suốt và xem trước badge màu sống trong trình sửa Role Discord).
- **Icon Sora Jam riêng (`mobile/app/ui/icons/jam.svg`, `frontend/index.html`, `mobile/app/ui/sora.slint`)**: Thay toàn bộ biểu tượng vô cực (`radio.svg`) trên Sora Jam bằng icon **Tai nghe + Sóng âm** đồng bộ PC & Mobile.
- **Thông báo vi hạt không cản trở (`mobile/app/ui/sora.slint`, `mobile/app/src/lib.rs`, `frontend/styles.css`, `frontend/app.js`)**: Dời thanh toast đáy màn hình thành **micro-pill nhỏ phía trên cùng** (`top: 8px` trên PC / `safe-area-insets.top + 8px` trên Mobile, `pointer-events: none`), tắt spam `"Đang mở/tải bài hát…"` dư thừa và thêm bộ đếm tự ẩn `status_expires_at` (`1.6s` thường / `3.2s` lỗi).
- **Kiểm chứng thực tế**: `tests/test_sora_jam_and_mood.py` **9/9 OK**, `sora-mobile-core` **43/43 OK (0 warnings)**, `cargo apk2 build --target x86_64-linux-android` **0 Rust warnings/errors**; kiểm chứng trực tiếp bằng ảnh chụp trên PC (`v16_pc_01`..`05`, 0 lỗi console/overflow) và `Yuna_API35` (`v16_mob_01`..`05b`, tạo/rời phòng live `NVSDRX` trên `sora-vibe-cloud`, chứng minh micro-pill tự biến mất sau `1.6s`, **0 lỗi logcat**). Giữ nguyên version dev chưa đẩy `Spotube_released`.

### Triển khai Track 1 (Tối ưu sâu) + Track 2 (Sora Jam không cần đăng nhập & Role kiểu Discord) + Track 3 (Sora Mood Flow) (`2026-12-15 00:44 (+07:00)`)

- **Phiên bản (GIỮ NGUYÊN theo `AGENTS.md`, chưa nâng version / chưa push `E:\Spotube_released`)**: Sora PC `v1.8.1`, Sora Mobile `v0.5.0` (`versionCode = 7`). Toàn bộ thay đổi nằm trên nhánh dev `nguyenhoanthien555-collab/Spotube` chờ duyệt phát hành (`PC v1.9.0` / `Mobile v0.6.0`).
- **Hạ tầng Firebase `sora-vibe-cloud`**:
  - Bật **Anonymous Auth** live trên `sora-vibe-cloud` và đồng bộ `firebase.json` (`"anonymous": true`).
  - Cập nhật và deploy [firestore.rules](firestore.rules) (qua specialist `firestore-rules-author`): thêm `/jam_meta/guest_counter` (atomic `increment: 1` cấp tên tuần tự `User-00000`, `User-00001`, ...), `/jam_rooms/{roomCode}` (`^[A-HJ-NP-Z2-9]{6}$`, chặn `list` quét phòng), và `/jam_rooms/{roomCode}/members/{memberUid}` (giữ nguyên toàn bộ rule `/users/{uid}` và `/users/{uid}/sync/{section}`).
- **Track 1 — Tối ưu sâu & 0 cảnh báo Rust**:
  - Xóa sạch toàn bộ 5 cảnh báo `dead_code` cũ (`lib.rs`, `lyrics.rs`, `player.rs`, `stream_resolver.rs`, `stream_proxy.rs`); sửa lỗi `CloudLibraryDoc` test literal trong `sora_cloud.rs`.
  - Cold-start nhanh: vẽ ngay `home_cache.json` + top 6 ảnh bìa, trì hoãn cloud auto-sync & update check `2.5s` sau khung hình đầu.
  - Tự làm mới stream URL khi tạm dừng / tuổi stream `>= 25 phút` (`Update::NeedsReopen` trong `player.rs` + xử lý tự nối lại vị trí cũ trong `lib.rs`) và củng cố `ACTION_AUDIO_BECOMING_NOISY` trong `SoraAudioPlayer.java`.
  - Phân tích dung lượng cache trực quan (`Ảnh bìa · Cache nhạc · Bài đã tải`, trần động `64–256 MiB`) và dọn LRU an toàn không xóa bài tải offline (`cover_cache.rs`, `settings.slint`).
- **Track 2 — Sora Jam (PC ↔ Mobile thời gian thực, không cần đăng nhập)**:
  - Rust core & client (`mobile/src/jam.rs`, `mobile/app/src/jam_client.rs`, `mobile/app/ui/jam.slint`, `mobile/app/src/lib.rs`) + Python backend & Web UI (`backend/sora_jam.py`, `backend/server.py`, `frontend/{index.html,styles.css,app.js,features.js}`).
  - **Không cần đăng nhập**: dùng tài khoản Sora Cloud nếu có, hoặc tự đăng nhập ẩn danh và cấp tên tuần tự bền vững **`User-00000`, `User-00001`, ...** (`jam_guest.json`).
  - **Role kiểu Discord** (tối đa `10` role/phòng, 2 role mặc định `Chủ phòng` / `Thành viên` không xóa được): tùy chỉnh tên, `12` màu Discord (+ hex trên PC), `4` quyền (`canControlPlayback`, `canAddQueue`, `canEditQueue`, `canManageMembers`), gán role & kick thành viên; hiển thị badge màu ở danh sách thành viên, dòng `"Thêm bởi ..."` trong hàng đợi chung, và reaction bay nổi (`🔥 ❤️ ✨ 😭 🎧`, ring buffer `12`).
  - **Đồng bộ `< 300ms`**: `ClockSync` qua HTTP `Date` + `RTT/2`, Anchor Timestamp + 3-tier drift correction (`<=300ms` bỏ qua, `300..1500ms` chỉnh tốc độ `0.96x`/`1.04x`, `>1500ms` seek `+180ms`), pre-buffer bài kế + lời đồng bộ trước `15s`, chỉnh lệch lời phòng `-2s..+2s`.
- **Track 3 — Sora Mood Flow & Taste Picker (PC + Mobile)**:
  - Rust (`mobile/src/mood_flow.rs`, `settings.rs`, `sync.rs`) + Python (`backend/mood_flow.py`, `app_state.py`, `sora_cloud.py`).
  - `6` mood 1 chạm (`Chạy xe đêm`, `Code tập trung`, `Mưa buồn nhẹ`, `Tăng năng lượng`, `Ngủ sâu` tự bật hẹn giờ ngủ `30p` + fade 8s, `Gu của bạn`) + `9` thể loại & thanh kéo `Quen thuộc ↔ Khám phá` (`0..100%`, đồng bộ 2 chiều qua Sora Cloud).
  - Chấm điểm gu thật (lượt nghe, khung giờ, phạt skip sớm `<25s`, cooldown `2h`), trộn radio YouTube Music + khám phá, chặn lặp cùng ca sĩ liên tiếp (`20–25` bài).
- **Kiểm chứng thực tế**:
  - `cargo test --manifest-path mobile\Cargo.toml`: **43/43 pass, 0 warnings**.
  - `tests/test_sora_jam_and_mood.py`: **9/9 pass** (`py_compile` + `node --check` exit 0).
  - `cargo apk2 build --target x86_64-linux-android`: **0 Rust warnings, 0 errors**, xuất `sora-mobile.apk` ký số thành công.
  - **Live Firebase E2E (`sora-vibe-cloud`)**: 2 client ẩn danh tạo/vào phòng `US64X7`, tự cấp `User-00001` → `User-00002`, tạo role Discord `DJ` (`#EC4899`), đồng bộ queue + reaction `🔥` (`RTT 72ms`, clock offset `-249ms`, drift `80ms → none`), dọn sạch phòng & user test (`HTTP 200`).
  - **Live Android E2E (`Yuna_API35`)**: app thật tạo phòng **`VYLQCZ`** (`RTT 55ms`), tự cấp **`User-00003`**, thêm bài vào hàng đợi chung với badge `Chủ phòng`; **0 lỗi** `AndroidRuntime` / `RustStdoutStderr`.
  - **Ảnh kiểm chứng**: PC (`v15_pc_01_home_mood_flow.png`, `v15_pc_02_jam_room.png`, `v15_pc_03_jam_role_editor.png`, `v15_pc_04_taste_picker.png`); Mobile (`v15_mob_01_home_mood_flow.png`, `v15_mob_02_taste_picker.png`, `v15_mob_03_jam_lobby.png`, `v15_mob_04_jam_room_fixed.png`, `v15_mob_04e_role_editor.png`, `v15_mob_05_settings_cache.png`).
  - Ghi chú nhỏ: `cargo test --manifest-path mobile\app\Cargo.toml --lib` trên Windows GNU gặp lỗi linker `aws-lc-sys` (`nanosleep64`), không ảnh hưởng Android NDK/APK hay `sora-mobile-core`.

### Phát hành chính thức Sora Mobile v0.5.0 (`versionCode = 7`) (`2026-12-14 22:54 (+07:00)`)

- **Phiên bản**: `mobile/app/Cargo.toml` `0.5.0`, `mobile/app/android/AndroidManifest.xml` `versionCode="7"` / `versionName="0.5.0"` (giữ nguyên Sora PC `v1.8.1`, không thay đổi `version.json` / `E:\Spotube`).
- **Build & Ký số (`aarch64-linux-android --release`, `NDK 30.0.16248370`, Skia cache `E:\sora_skia_cache\0.157.0`)**:
  - Xuất [Sora-Android-ARM64.apk](file:///E:/Spotube_released/Sora-Android-ARM64.apk): `14,697,092` bytes, SHA-256 `82907d5cd25ad845750734fccd24f9d387b9d3982998b8f4fdc23c45873463f0`.
  - `apksigner verify --print-certs`: SHA-1 `1aad3c31ea6fc6a924fa8992ce69f88fca1a3610` (trùng chứng chỉ phát hành trước đó, cài đè giữ nguyên đăng nhập Google).
  - `aapt2 dump badging`: `package='app.soravibe.mobile'`, `versionCode='7'`, `versionName='0.5.0'`, `minSdkVersion:'26'`, `targetSdkVersion:'35'`, `native-code: 'arm64-v8a'`.
  - `llvm-nm -u libsora_mobile.so`: **0** symbol `hash_memory` thiếu.
  - Cập nhật [mobile_version.json](file:///E:/Spotube_released/mobile_version.json) (UTF-8 không BOM).
- **Tổng hợp tính năng phát hành**: Toàn bộ **Sora Mobile 2.0 ("Velvet Editorial + Liquid Capsule")** (`35416b2`), lời bài hát đa nguồn **`LRCLib` + `NetEase`** tự sáng `SYNC` ngay từ `0:00` (`a9660e6`), thẻ lời kính trong suốt + tự ẩn dòng phụ trùng ngôn ngữ `Song ngữ` (`289520e`).

### Thẻ lời kính trong suốt & loại bỏ nhân đôi dòng lời trùng ngôn ngữ (`2026-12-14 22:39 (+07:00)`)

- **Song ngữ thông minh (`mobile/app/src/lib.rs`, `mobile/app/ui/sora.slint`)**:
  - Thêm `norm_lyric_cmp()` trong `render_translation` và guard so sánh ở UI (`inline-lyrics-card` & `lyrics-scroll`): tự ẩn dòng phụ khi trùng lời gốc (bài tiếng Việt chỉ hiện 1 dòng sạch, bài ngoại mới hiện song ngữ).
  - Đổi nhãn pill / menu sang **`Lời gốc`** / **`Song ngữ`** / **`Phiên âm`** / **`English`**.
- **Nền kính trong suốt đồng bộ (`mobile/app/ui/sora.slint`)**:
  - Gỡ lớp phủ đục `Theme.ambient-color` bên trong `inline-lyrics-card`, giữ thuần `Theme.current.surface` + viền mảnh `border` đồng nhất với Tìm kiếm / Thư viện / Quick-Picks.
- **Kiểm chứng thực tế (`Yuna_API35`)**:
  - `sora-mobile-core`: **33/33 pass**; `cargo apk2 build --lib --target x86_64-linux-android` thành công sạch (**0 lỗi**); `adb logcat -d *:E`: **0 lỗi** `AndroidRuntime` / `FATAL` / `dlopen` / `Skia` / `EGL` / `Slint`.
  - Ảnh kiểm chứng: [v14_01_np_glass_lyrics.png](v14_01_np_glass_lyrics.png), [v14_02_np_glass_scroll.png](v14_02_np_glass_scroll.png), [v14_03_lyrics_fullscreen_clean.png](v14_03_lyrics_fullscreen_clean.png).

### Đồng bộ lời bài hát đa nguồn (`LRCLib` + `NetEase`) & tự hiện `SYNC` ngay từ `0:00` (`2026-12-14 22:29 (+07:00)`)

- **Nguyên nhân gốc đã xử lý triệt để**:
  - `lyrics::get_lrclib()` trước đây trả sớm khi `lrclib.net/api/get` chỉ có bản plain (chưa có timestamp) và điểm cộng synced `+40` quá nhỏ nên các bài như *Giá Như Anh Là Em — Lệ Quyên* bị rơi về plain text; đồng thời chưa có fallback `NetEase Cloud Music`.
  - `request_lyrics()` trước đây bị chặn `if ui.get_page() != 5 { return; }` và bỏ qua bài đã cache plain nên không tự nâng cấp sang synced; `active_lyric` trả `-1` trước timestamp dòng 0 khiến màn hình đầu bài không sáng câu nào.
- **Thay đổi đã thực hiện (giữ dev branch `nguyenhoanthien555-collab/Spotube`, chưa nâng version / chưa push `Spotube_released`)**:
  - **`mobile/app/src/lyrics.rs`**: Không trả sớm plain-only từ `/api/get`; tăng ưu tiên synced lên `+140` trên LRCLib `/api/search` (`title artist` → fallback `title`); thêm **NetEase Cloud Music LRC** (`strip_netease_credits` lọc `作词`/`作曲`/`编曲`/`制作人`…) cho cả tự động lẫn tìm lời thủ công (`search_lrclib`); thêm unit test ưu tiên synced + lọc credit NetEase.
  - **`mobile/app/src/lib.rs`**: Bỏ chặn `page != 5`, gọi `request_lyrics` ngay lúc khởi động app; thêm `lyrics_sync_upgraded` để tự nâng cấp nền cho bài trước đó mới lưu plain (giữ nguyên plain nếu không tìm thấy bản synced); mặc định `active_lyric = 0` khi có lời `synced` để sáng câu đầu ngay ở `0:00`.
  - **`mobile/app/ui/sora.slint`**: Thẻ lời inline trên Now Playing hiển thị badge **`SYNC`**, dùng `focus-idx = max(0, active-lyric)` cả inline lẫn toàn màn hình, giới hạn khung plain `220px` và thêm nút **`Tìm bản đồng bộ`** khi chỉ có lời chữ.
- **Kiểm chứng thực tế (`Yuna_API35`, `NDK 30.0.16248370`)**:
  - `sora-mobile-core`: **33/33 pass**; `cargo apk2 build --lib --target x86_64-linux-android` thành công sạch (**0 lỗi**); `adb logcat -d *:E`: **0 lỗi** `AndroidRuntime` / `FATAL` / `dlopen` / `Skia` / `EGL` / `Slint`.
  - Bài *Giá Như Anh Là Em — Lệ Quyên* tự động nâng cấp từ plain sang **`SYNC`** ngay lúc mở app: [v13_01_np_synced_top.png](v13_01_np_synced_top.png), [v13_02_np_synced_scroll.png](v13_02_np_synced_scroll.png), [v13_03_lyrics_fullscreen_synced.png](v13_03_lyrics_fullscreen_synced.png).

### Thiết kế mới toàn diện **Sora Mobile 2.0 ("Velvet Editorial + Liquid Capsule")** & Lời bài hát inline kiểu Spotify (`2026-12-14 22:16 (+07:00)`)

- **Chưa nâng phiên bản / chưa phát hành `Spotube_released`** (giữ `mobile/app/Cargo.toml` `0.4.1`, `versionCode = 6` trên nhánh dev `nguyenhoanthien555-collab/Spotube` chờ duyệt phát hành `v0.5.0`).
- **Design System & Nền mờ động (`cover_cache.rs`, `lib.rs`, `theme.slint`, `controls.slint`, `settings.rs`)**:
  - Thêm 3 icon Feather SVG mới (`chevron-down.svg`, `more-horizontal.svg`, `lyrics.svg`).
  - Thêm `make_blurred_backdrop()` tạo ảnh mờ `48×48` RGBA đục nhẹ (`< 0.5ms` trên worker nền) và nối `now-backdrop` vào `Theme` + tự nạp ảnh bìa bài đang lưu trong `queue.json` ngay lúc khởi động app.
  - Đổi mặc định `visualizer_mode` sang `"off"` (test `sora-mobile-core` đã cập nhật); tinh chỉnh bảng màu `Obsidian Dark` (`#08090D` canvas), hạ viền gắt trên `velvet-sunset`/`golden-luxury`, nâng cấp `Chip` pill, `IconButton` tròn, `VisualizerBars` thanh mảnh `3px`.
  - **Sửa triệt để lỗi màu trắng đục trên theme kính trong suốt (`Liquid Glass`)**: loại bỏ hoàn toàn `surface.with-alpha(...)` / `hover.with-alpha(...)` (`MATCH_COUNT=0`) vì trong Slint `.with-alpha()` ghi đè alpha thay vì nhân, làm `#ffffff14` biến thành nền trắng đặc chữ trắng khó đọc.
- **Shell Chrome & Toàn bộ màn hình (`sora.slint`, `settings.slint`, `account.slint`)**:
  - **Topbar 1 tầng** (ẩn trên Now Playing; lời chào theo giờ Việt Nam `greeting_text()` trên Trang chủ; bỏ toàn bộ tiêu đề trùng lặp ở Trang chủ / Tìm kiếm / Hàng đợi / Thư viện / Cài đặt / Tài khoản).
  - **Floating Liquid Capsule Mini-Player (`60dp`)** với ảnh bìa, tên bài/ca sĩ, Tim, nút Play tròn và vạch tiến độ `2.5px` sát đáy (giữ nguyên vuốt lên mở Now Playing / trái-phải đổi bài).
  - **Bottom Nav 4 tab 100% tiếng Việt** (`Trang chủ`, `Tìm kiếm`, `Thư viện`, `Hàng đợi`) có thanh chỉ báo mảnh trên đỉnh (bỏ hộp nâu cũ).
  - **Trang chủ**: dải lọc nhanh + lưới **Quick-Picks 2 cột** (`58px`, vùng chữ `50px` hiển thị đủ 3 dòng không cắt chữ) + kệ ngang **editorial không khung viền** (`Khám phá cho bạn`, `Tuyển tập nổi bật`) có đổ bóng mềm + danh sách `Đã tải offline` phẳng (giữ nguyên `home-viewport` khóa trục mượt).
  - **Now Playing kiểu Spotify**: nền Dynamic Blurred Cover theo từng bài, header siêu gọn (`⌄` / `ĐANG PHÁT` / `⋯` mở menu nhanh), bìa lớn có thu nhẹ khi tạm dừng, tiêu đề căn trái + Tim/`+`, Play tròn `64–66dp`, **hàng nút icon gọn** (`DSP` · `Hẹn giờ` | `Tải xuống` · `Hàng đợi`, bỏ text pill rườm rà), và **thẻ Lời bài hát live inline nằm ngay dưới cùng trang** (vuốt xuống đọc ngay không cần bật tab, có nút `Mở rộng` mở toàn màn hình karaoke + `Dịch: Việt` không lỗi ký tự + popover chỉnh lệch lời/tìm lời).
  - **Hàng đợi**: danh sách phẳng có ảnh bìa, tên bài dài thoáng gấp đôi, thay 3 nút vuông `^`/`v`/`x` bằng 1 nút `⋯` mở action sheet gọn (`Lên`, `Xuống`, `Xóa`).
  - **Tìm kiếm & Thư viện**: ô search pill + lưới 6 thẻ tâm trạng hài hòa theo theme (vạch accent mảnh, bỏ 6 màu neon sặc sỡ); Thư viện Việt hóa 100% (`Playlist`, `Đã thích`, `Album`, `Nghệ sĩ` ảnh tròn, thẻ `Đã tải offline` & nhóm `Trên thiết bị` đồng nhất tông màu).
- **Kiểm chứng thực tế (`Yuna_API35`, `NDK 30.0.16248370`)**:
  - `sora-mobile-core`: **33/33 pass**; `cover_cache::tests::creates_48x48_opaque_blurred_backdrop` đã bổ sung.
  - `cargo apk2 build --lib --target x86_64-linux-android` thành công sạch (**0 lỗi**); `adb logcat -d *:E`: **0 lỗi** `AndroidRuntime` / `FATAL` / `dlopen` / `Skia` / `EGL` / `Slint`.
  - Ảnh kiểm chứng trực quan: `v12_final_01_home.png`, `v12_final_02_now_playing_top.png`, `v12_final_03_now_playing_lyrics_scroll.png`, `v12_fix_02_search_glass.png`, `v12_fix_03_library_glass.png`, `v12_fix_04_lyrics_glass.png`, `v12_fix_05_settings_glass.png`, `v12_08_queue_menu.png`, `v12_12_home_light.png`, `v12_13_home_obsidian.png`.

### Phát hành chính thức Sora PC v1.8.1 & Sora Mobile v0.4.1 (`versionCode = 6`) (`2026-12-14 21:06 (+07:00)`)

- **Sora PC `v1.8.1`** (`version.json` `1.8.1`, cache-bust `?v=20` trên `frontend/index.html` & `main.py`, `appVersion: "1.8.1"` trong `frontend/app.js`):
  - Đồng bộ có chọn lọc lên `E:\Spotube` (`version.json`, `frontend/app.js`, `frontend/index.html`, `backend/sora_cloud.py`, giữ patch phẫu thuật `api_home` trong `backend/server.py`, chỉ sửa `/?v=20` trong `main.py`; không kéo `mobile_bridge.py`/`mobile_google.py`).
  - Kiểm thử `TestClient` trên `E:\Spotube\backend\server.py` (cả chế độ Rust `.pyd` lẫn `FAST_ANYTHING_DISABLE=1`): `/api/health` (`200`, `1.8.1`), `/api/home` (`200`, `12` sections), `/api/cloud/status` (`200`, `sora-vibe-cloud`, `signedIn: True`), `lyrics_service` (`2`, `142.0`), `data/state.json` nguyên vẹn 100% (`834EC791E5D4EAD4178742FC336DD6510585EBD5AC5CBBBAC1B5A9C25ECB7F02`).
  - Đóng gói `E:\Spotube_released\Sora_Setup.exe` (`25975296` bytes / `24.77 MB`, SHA-256 `022c00361851551d1f2dbd58efa47b0c2581ca75b5051c3c38d553c393f48a89`); kiểm tra Reflection `.NET` xác nhận resource `version.json` = `1.8.1` (UTF-8 không BOM), có `backend/sora_cloud.py`, và chỉ có mục thư mục rỗng `data/` (`0` bytes).
  - Bao gồm: đồng bộ trang Home YouTube Music cá nhân hóa 2 chiều PC ↔ Mobile (`homePicks`/`homeFeatured`), sửa lỗi Google Sign-In OAuth trên PC (`localhost`/`127.0.0.1` đã cập nhật trên `sora-vibe-cloud`), và chèn gợi ý cá nhân hóa khi PC chưa có cookie YTM.
- **Sora Mobile `v0.4.1` (`versionCode = 6`)** (`mobile/app/Cargo.toml` `0.4.1`, `mobile/app/android/AndroidManifest.xml` `versionCode="6"` / `versionName="0.4.1"`):
  - Build `--release` (`aarch64-linux-android`, `NDK 30.0.16248370`, Skia cache `E:\sora_skia_cache\0.157.0`) và ký bằng `debug.keystore` đúng chứng chỉ phát hành (`SHA-1: 1aad3c31ea6fc6a924fa8992ce69f88fca1a3610`).
  - Kiểm chứng `aapt2 dump badging`: `package='app.soravibe.mobile'`, `versionCode='6'`, `versionName='0.4.1'`, `minSdkVersion:'26'`, `targetSdkVersion:'35'`, `native-code: 'arm64-v8a'`; `llvm-nm -u`: **0** symbol `hash_memory` thiếu.
  - Xuất `E:\Spotube_released\Sora-Android-ARM64.apk` (`14422660` bytes, SHA-256 `056f91521df75aef61e651469c78f0f43941834918921925ddf229cd0bbf9437`) và cập nhật `E:\Spotube_released\mobile_version.json` (UTF-8 không BOM).
  - Bao gồm: đồng bộ Home YouTube Music cá nhân hóa từ Sora Cloud (`RDAMVM` + chặn `FEmusic_home` ẩn danh ghi đè), sửa tận gốc vuốt ngang kéo nhầm dọc bằng `home-viewport` khóa trục, lưới Theme 2 cột gọn gàng trong Cài đặt, chuyển lời gọi JNI sang worker nền và gỡ animation thừa.
- **Lưu ý sau phát hành**: tiến trình `E:\Spotube\Sora.exe` cũ đang chạy trong RAM (PID `34904`) cần cập nhật/khởi động lại 1 lần để nạp `v1.8.1` (`sora_cloud.py` mới).

### Đồng bộ trang Home YouTube Music cá nhân hóa 2 chiều PC ↔ Mobile (`homePicks` / `homeFeatured`) (`2026-12-14 19:01 (+07:00)`)

- **Nguyên nhân gốc đã xác định**:
  - Sora PC (`E:\Spotube`) đã đăng nhập cookie YouTube Music nên hiển thị đúng trang Home cá nhân hóa (`Song mixes`, `Listen again`, `Albums for you` — RPT MCK, Sơn Tùng M-TP, Joji, Đánh Đổi, J-Pop Hits 2026), nhưng `backend/sora_cloud.py` trước đây chưa đồng bộ Home lên Sora Cloud (`users/{uid}/sync/library`).
  - Sora Mobile khi đăng nhập Google qua Sora Cloud (Firebase Auth) không có cookie `ytm_auth`, nên `youtube::home_feed()` gọi `FEmusic_home` ẩn danh và trả về bảng xếp hạng Top 100 VN ngẫu nhiên, ghi đè trang Home cả lúc mở app lẫn khi bấm Làm mới.
- **Thay đổi đã thực hiện (giữ nguyên `firestore.rules` `schemaVersion == 1`, giữ nguyên version `1.8.0`/`0.4.0` chờ duyệt phát hành)**:
  - **Shared Cloud Schema (`mobile/src/library.rs`, `mobile/src/sync.rs`, `mobile/app/src/sora_cloud.rs`)**: Bổ sung `home_picks` (max `40`), `home_featured` (max `20`), `home_updated_at` (`#[serde(default)]`, tương thích ngược 100% JSON cũ) với gộp LWW **không bao giờ để phía rỗng ghi đè phía có dữ liệu** và cắt gọn an toàn dưới `380 KiB`; cập nhật `library_content_eq`.
  - **Sora PC (`backend/sora_cloud.py`, `backend/server.py`, đồng bộ sang `E:\Spotube`)**: Thêm `_collect_ytm_home()` lọc bỏ các mix riêng tư cần cookie (`LM`, `SE`, `RDTMAK*`, `RDT*` trừ `RDCLAK*`), đồng bộ `homePicks`/`homeFeatured`/`homeUpdatedAt` trong `merge_library_docs` và `sora_cloud_cache.json`; `GET /api/home` tự hẹn đồng bộ nền khi `refresh=1` và chèn gợi ý cá nhân hóa từ Sora Cloud khi máy PC chưa có cookie YTM.
  - **Sora Mobile (`mobile/app/src/youtube.rs`, `mobile/app/src/lib.rs`)**: Thêm `personalized_home_feed(seed_ids, target_songs)` dùng `youtubei/v1/next` (`RDAMVM{id}`) ghép vòng tròn (round-robin) từ tối đa 3 bài hát hạt giống của tài khoản; ưu tiên hiển thị Home theo tài khoản (`ytm_auth` → `personalized_home` + `library.home_picks` / `library.home_featured` → `liked`/`recent` → khách); chặn `FEmusic_home` ẩn danh ghi đè khi đã đăng nhập Sora Cloud; dọn `home_picks`/`home_featured` khi đăng xuất Sora Cloud.
- **Kiểm chứng thực tế**:
  - **Python tests (`tests.test_sora_cloud_pc`, `tests.test_pc_playback_stability`, `tests.test_audio_stream`)**: **13/13 pass (`1.147s`)** (gồm test lọc `RDTMAK*`, LWW bảo toàn Home, và overlay `/api/home`).
  - **Rust core tests (`sora-mobile-core`)**: **33/33 pass** (gồm `merges_home_feed_lww_and_preserves_non_empty_side`).
  - **Live probe `youtubei/v1/next` không cookie** với seed `UyBrEfSNaik`: HTTP `200`, `50` bài đúng gu (`Nguyễn Văn Mười`, `Tìm Em`, `' NHỨC TIỀM THỨC |`).
  - **Live sync `E:\Spotube` → `sora-vibe-cloud`**: `homePicks: 40`, `homeFeatured: 20` (`Nếu Như Ta Chẳng Còn (feat. A$AP Ướt Mi)`, `Hits of 2026`, `J-Pop Hits 2026`…), read-back xác nhận trực tiếp trên Firestore (phát hiện `E:\Spotube\Sora.exe` PID `34904` đang chạy bản cũ trong RAM từ `16:19` nên cần khởi động lại Sora PC 1 lần để nạp `sora_cloud.py` mới).
  - **Android `x86_64` debug APK trên `Yuna_API35`**: Build sạch, `0` lỗi `AndroidRuntime`/`FATAL`/`dlopen`/`Skia`/`EGL`; sau khi bấm Làm mới, `personalized_home_feed` thay thế bảng xếp hạng ẩn danh (`v11_mobile_home.png`) bằng gợi ý khớp lịch sử nghe (`v11_mobile_home_after_refresh.png`).

### Sửa lỗi Google OAuth PC (`auth/unauthorized-domain`) & Khắc phục tận gốc xung đột vuốt ngang/dọc + lag trên Sora Mobile (`2026-12-14 16:18 (+07:00)`)

- **Sora PC Google Sign-In (`sora-vibe-cloud`) — Đã sửa trực tiếp trên Firebase (hiệu lực ngay)**:
  - Nguyên nhân gốc: truy vấn `identitytoolkit.googleapis.com/admin/v2/projects/sora-vibe-cloud/config` xác nhận `authorizedDomains` chỉ có `['sora-vibe-cloud.firebaseapp.com', 'sora-vibe-cloud.web.app']`, thiếu cả `localhost` và `127.0.0.1`.
  - Đã `PATCH` và `GET` xác nhận `authorizedDomains` mới: `['sora-vibe-cloud.firebaseapp.com', 'sora-vibe-cloud.web.app', 'localhost', '127.0.0.1']`.
  - Kiểm chứng thực tế bằng Playwright Chrome headless mở `http://localhost:<port>/api/cloud/google/page` và bấm `#btn-google`: popup Google OAuth chuyển thẳng sang `https://sora-vibe-cloud.firebaseapp.com/__/auth/handler` → màn hình `"Sign in with Google"` sạch sẽ, **0** lỗi `auth/unauthorized-domain` (`pc_google_auth_fixed.png`, `pc_google_auth_fixed_popup.png`).
- **Sora Mobile — Sửa tận gốc vuốt ngang kéo nhầm xuống & tối ưu độ mượt (giữ nguyên `0.4.0`, chưa phát hành `Spotube_released` chờ duyệt)**:
  - **Nguyên nhân gốc (`i-slint-core-1.19.1`)**: `Flickable::should_capture_mouse_direction()` không so sánh `|dx|` với `|dy|` nên `ScrollView` dọc bên ngoài cướp mọi cú vuốt ngang lệch `>= 8dp`, đồng thời `DelayForwarding(100ms)` khi replay gửi `MouseEvent::Exit` xóa trạng thái nhấn của `Flickable` lồng bên trong.
  - **Home (`mobile/app/ui/sora.slint`)**: Thay `ScrollView` + 2 `Flickable` lồng nhau bằng **Unified Axis-Locked Gesture Viewport** (`home-viewport`) có đúng 1 `TouchArea` cấp trên cùng (0 độ trễ 100ms), khóa trục cứng (`axis-lock`: `abs(dx) >= abs(dy) * 0.8` trên `Khám phá` / `Tuyển tập nổi bật`), đặt vị trí `x:`/`y:` trực tiếp tránh layout thrash, momentum fling `cubic-bezier(0.22, 1.0, 0.36, 1.0)` theo đồng hồ `now-ms()` đơn điệu, và hit-test click chính xác sau khi cuộn.
  - **Settings (`mobile/app/ui/settings.slint`)**: Thay `gallery := Flickable` và `anime-gallery := Flickable` bằng **lưới 2 cột** gọn gàng (hiển thị 6 preset kèm nút `Xem thêm (16)` / `Thu gọn` và toàn bộ thẻ Anime) — không còn bất kỳ `Flickable` nào lồng trong `ScrollView` trên toàn ứng dụng.
  - **Gỡ lag & JNI UI-thread**:
    - `mobile/app/src/player.rs`: Chuyển toàn bộ 6 lời gọi JNI (`updateMetadataRich`, `updateProgress`, `performHaptic`, `prepareNext`, `clearStandby`, `stopService`) sang worker nền `sora-jni-worker` gắn JVM vĩnh viễn và cache `GlobalRef` class (giảm gọi `loadClass` trên UI thread về 0).
    - `mobile/app/Cargo.toml`: Bỏ feature thừa `renderer-femtovg` ở target Android (backend dùng Skia OpenGL ES).
    - `mobile/app/ui/sora.slint` & `mobile/app/src/lib.rs`: Gỡ `animate width` trên `SeekTrack`, gỡ `animate background` trên gradient nền 72%, gỡ `animate content-y` trên `lyrics-scroll` để kéo lời 1:1 tức thì, dùng màu đặc `Theme.current.surface` cho `TrackRow` khi không có hình nền, gộp 2 `TouchArea` trên Mini-Player thành 1 vùng vuốt thống nhất, và chỉ cập nhật `duration`/`elapsed`/`active_lyric` khi thực sự thay đổi (kèm `sync-active-lyric` khi mở Now Playing).
- **Kiểm chứng thực tế (`Yuna_API35`, `NDK 30.0.16248370`)**:
  - `sora-mobile-core`: **32/32 pass**.
  - Build `x86_64-linux-android` debug APK thành công sạch sẽ.
  - Test vuốt chéo trên `Khám phá` (`920,740 → 160,880`, lệch dọc +140px): `Khám phá` trượt ngang sang `Như Một Người Rừng` / `Thành Đô` trong khi `Tuyển tập nổi bật` & `Đã tải` **đứng yên tuyệt đối** (`v10_01_home_before.png` → `v10_02_home_after_hswipe.png`).
  - Test vuốt dọc bắt đầu ngay trên `Khám phá` (`540,850 → 540,320`): cuộn dọc mượt lộ đủ 5 bài đã tải (`v10_03_home_after_vswipe.png`).
  - Test vuốt chéo trên `Tuyển tập nổi bật` (`920,1400 → 180,1520`, lệch dọc +120px): trượt ngang sang `Global Top 100`, **không** trượt dọc (`v10_03b_featured_hswipe.png`).
  - Test tap card sau khi cuộn: phát ngay `Như Một Người Rừng — OSAD, Hà An Huy` (`v10_04a_settings_top.png`).
  - Test lưới Theme 2 cột + cuộn dọc Settings (`v10_04a_settings_top.png`, `v10_04_settings_grid.png`, `v10_06_settings_anime.png`), mở Now Playing bằng Mini-Player thống nhất (`v10_05a_now_playing.png`), kéo dọc Lời bài hát 1:1 (`v10_05_lyrics.png`, `v10_05b_lyrics_scrolled.png`).
  - `adb logcat -d *:E`: **0** lỗi `AndroidRuntime` / `FATAL` / `dlopen` / `Skia` / `EGL`.

### Phát hành chính thức Sora PC v1.8.0 & Sora Mobile v0.4.0 (`versionCode = 5`) (`2026-12-14 15:52 (+07:00)`)

- **Sora PC `v1.8.0`** (`version.json` `1.8.0`, cache-bust `?v=19` trên `frontend/index.html` & `main.py`, `appVersion: "1.8.0"` trong `frontend/app.js`):
  - Đồng bộ có chọn lọc lên `E:\Spotube` (không kéo `mobile_bridge.py` / `mobile_google.py`, giữ nguyên 100% `data/state.json` — xác thực `STATE_UNTOUCHED=True`).
  - Kiểm thử `TestClient` trên `E:\Spotube\backend\server.py`: `/api/health` (`200`, `1.8.0`), `/api/cloud/status` (`200`, `sora-vibe-cloud`), `/api/cloud/google/start?open=0` (`200`), `/api/discord/test` (`200`), `/api/library/{liked,albums,artists}` (`200`).
  - Đóng gói `E:\Spotube_released\Sora_Setup.exe` (`25974272` bytes / `24.77 MB`, SHA-256 `7ad89796b64b2f02fee63681b0568d89ba42ced88872969b13df5e05f9550924`); kiểm tra Reflection `.NET` xác nhận resource `version.json` = `1.8.0`, có `backend/sora_cloud.py`, và `data/` hoàn toàn rỗng (không rò rỉ dữ liệu cá nhân).
- **Sora Mobile `v0.4.0` (`versionCode = 5`)** (`mobile/app/Cargo.toml` `0.4.0`, `mobile/app/android/AndroidManifest.xml` `versionCode="5"` / `versionName="0.4.0"`):
  - Build `--release` (`aarch64-linux-android`, `NDK 30.0.16248370`, Skia cache `E:\sora_skia_cache\0.157.0`) và ký bằng `debug.keystore` đúng chứng chỉ phát hành trước đó (`SHA-1: 1aad3c31ea6fc6a924fa8992ce69f88fca1a3610` — hỗ trợ cập nhật đè trực tiếp trên máy người dùng và giữ nguyên đăng nhập Google Firebase).
  - Kiểm chứng `aapt2 dump badging`: `package='app.soravibe.mobile'`, `versionCode='5'`, `versionName='0.4.0'`, `minSdkVersion: 26`, `targetSdkVersion: 35`, `native-code: 'arm64-v8a'`; `llvm-nm -u`: **0** symbol `hash_memory` thiếu.
  - Xuất `E:\Spotube_released\Sora-Android-ARM64.apk` (`14377604` bytes, SHA-256 `a432c8594c2fc523784cb753ae5556b57e4959ff15e64926d7b397afa300d274`) và cập nhật `E:\Spotube_released\mobile_version.json` (UTF-8 không BOM).

### Nâng cấp độ mượt & tính năng Sora Mobile + Đồng bộ thống nhất Google / Sora Cloud PC ↔ Mobile + Nâng cấp Sora PC (`2026-12-14 15:13 (+07:00)`)

- **Sora Mobile — Độ mượt 60 FPS, phát 0ms & tính năng mới** (giữ nguyên `mobile/app/Cargo.toml` `0.3.0` chờ duyệt phát hành):
  - **UI & Animations 60 FPS**: Nâng cấp `VisualizerBars` (`mobile/app/ui/controls.slint`) chạy trực tiếp bằng Slint `animation-tick()` ở 60 FPS không phụ thuộc timer Rust 90ms; thêm `animate width` mượt cho `SeekTrack`, `animate content-y` & chuyển màu cho `lyrics-scroll`, bỏ `viz-phase` thừa khỏi các `TrackRow`, đổi card Home sang nền đặc `Theme.current.surface` giảm overdraw FemtoVG, thêm Skeleton shimmer trên Home & Search (`mobile/app/ui/sora.slint`), đổi vòng lặp UI sang `180ms`.
  - **Cover Cache, Home Cache & Audio Cache 300 MB**: Pre-resize JPEG thumbnail (`256px`/`720px`) trước khi lưu đĩa kèm counter `AtomicUsize` dọn cache mỗi 32 lần ghi & cập nhật ảnh theo đúng trang đang mở (`cover_cache.rs`, `lib.rs`); thêm `home_cache.json` stale-while-revalidate mở Home tức thì; thêm **300 MB LRU Disk Audio Cache** (`.head` 512 KB + `.full` atomic + hiển thị/xóa trong `settings.slint`), tự pre-resolve & prefetch 512 KB bài kế tiếp (`stream_proxy.rs`), và standby `MediaPlayer` preload pool (`SoraAudioPlayer.java` `prepareNext`/`tryAdoptStandby`).
  - **Cử chỉ, Haptics, Queue, Lời & Màn hình khóa**: Thêm cử chỉ Mini-Player (vuốt lên mở Now Playing, vuốt trái bài tiếp, vuốt phải bài trước) kèm rung Haptic (`VIBRATE`, `SoraPlaybackService.performHaptic`); thêm chip `Tiếp theo:` trên Now Playing & nút `Xóa hàng đợi` (`queue.rs::clear_upcoming`); thêm thanh chỉnh **Lyric Offset** (`-0.5s/-0.1s/offset/+0.1s/+0.5s`) + **Tìm lời thủ công LRCLib** lưu vào `lyrics_overrides.json` (`lyrics.rs`); nâng cấp `SoraPlaybackService.java` với **ảnh bìa album thật** (`LargeIcon`, `METADATA_KEY_ALBUM_ART`, `METADATA_KEY_ART`), `METADATA_KEY_DURATION`, tiến độ `PlaybackState` và `onSeekTo`.
- **Đồng bộ thống nhất Google / Sora Cloud PC ↔ Mobile (Zero new pip deps, giữ nguyên `firestore.rules`)**:
  - Tạo **`backend/sora_cloud.py`** tương thích byte-for-byte với `mobile/src/sync.rs` (`schemaVersion: 1`, payload `<= 380 KiB`, owner-only `users/{uid}` và `users/{uid}/sync/{library,history,settings}`).
  - Hỗ trợ **Đăng ký / Đăng nhập Email / Quên mật khẩu / Xóa tài khoản** và **Đăng nhập Google 1 chạm trên Sora PC** (mở trình duyệt qua `http://localhost:{port}/api/cloud/google/page?flow=...` dùng Firebase Auth `10.14.1` `signInWithPopup` + fallback `signInWithRedirect`, xác thực `idToken` độc lập phía backend bằng `accounts:lookup` -> dùng **cùng Firebase `uid`** với Sora Mobile).
  - **Tự động mirror thư viện YouTube Music trên PC lên Sora Cloud** (`autoMirrorYtm: true`: Likes, Playlist tiền tố `ytmpl_`, Album, Nghệ sĩ) để khi đăng nhập cùng tài khoản Google trên điện thoại sẽ nhận trọn vẹn thư viện PC và đồng bộ 2 chiều cả Likes, Playlist (`mobpl_`/`localpl_`), Lịch sử (`stats_service.export_sessions`/`merge_cloud_sessions`), Mini Wrapped và Cài đặt (`theme`, `audioDsp`, `speed`, `lyricsBilingual`, `endless`).
  - Nối các endpoint `/api/cloud/*` (`Cache-Control: no-store`), auto-sync debounced trong `backend/server.py`, trộn dữ liệu cloud vào `/api/library/{liked,albums,artists}`, thêm nút **Sora Cloud** + avatar trên sidebar, modal tài khoản và **Card 1 "Tài khoản Sora & Đồng bộ PC ↔ Mobile"** trong Settings (`frontend/index.html`, `frontend/app.js`, `frontend/styles.css`).
- **Hoàn thiện Sora PC**:
  - Thêm thanh **Lyric Offset trực tiếp** (`-0.5s`, `-0.1s`, `[offset]`, `+0.1s`, `+0.5s`) ngay trên Now Playing (cập nhật câu hát tức thì + lưu debounced); thêm ô **lọc nhanh** trong tab Cache phát Offline (`frontend/features.js`) và nâng cấp `renderTrackTable()` lên **chunked rendering** (60 bài/đợt qua `IntersectionObserver` + nút `Tải thêm` khi `> 80` bài).
  - Thêm `DiscordRPCService.test_connection()` (`backend/discord_rpc.py`), `POST /api/discord/test`, nút **Kiểm tra** và hướng dẫn rõ khi Discord từ chối Client ID.
  - Bổ sung cập nhật `navigator.mediaSession.setPositionState` định kỳ cho Windows Media Controls / SMTC (`frontend/app.js`).
- **Kiểm chứng thực tế & Tài nguyên đĩa**:
  - **Rust core tests**: `sora-mobile-core` **32/32 pass** (`CARGO_TARGET_DIR=E:\sora_cargo_target`).
  - **Python tests & JS syntax**: `tests.test_sora_cloud_pc tests.test_pc_playback_stability tests.test_audio_stream tests.test_mobile_google` **15/15 pass trong `1.648s`**; `backend.lyrics_service` pass cả chế độ Rust `.pyd` và `FAST_ANYTHING_DISABLE=1`; `node --check frontend/app.js` & `frontend/features.js` exit `0`.
  - **Live Firebase E2E 2-way Sync (`sora-vibe-cloud`)**: Tạo tài khoản tạm -> đẩy `library`, `history`, `settings` lên Firestore thật (**0 lỗi `PERMISSION_DENIED`**) -> kéo sang thiết bị 2 khớp hoàn toàn (liked, playlist, session, theme `tokyo-night`, dịch `vi`) -> xóa tài khoản tạm sạch sẽ.
  - **Android builds (`NDK 30.0.16248370`, Skia cache tại `E:\sora_skia_cache`)**: Build thành công `x86_64` debug APK (`E:\sora_cargo_target\debug\apk\sora-mobile.apk`) và `aarch64-linux-android --release` `libsora_mobile.so` (`llvm-nm -u` **0** symbol `hash_memory` thiếu). Ổ `C:` giữ sạch **41.25 GB trống**, ổ `E:` **172.22 GB trống**.
  - **Kiểm chứng trực quan trên thiết bị thật/emulator**:
    - Mobile (`Yuna_API35`): Home (`v9_01_home.png`), vuốt lên Mini-Player mở Now Playing kèm Visualizer 60 FPS & chip `Tiếp theo:` (`v9_02_now_playing.png`), tab Lời + nút `Tìm lời` (`v9_03_lyrics_offset.png`), Queue + `Xóa hàng đợi` (`v9_04_queue.png`), Notification MediaStyle Android 15 có **ảnh bìa thật tràn viền** (`v9_05_notif.png`), vuốt trái Mini-Player chuyển tức thì sang `Kẻ Say Tình 3` (`v9_06_after_swipe_next.png`), **0** crash `AndroidRuntime:E`.
    - Sora PC: `/api/cloud/google/page` trả HTTP `200` (5384 bytes), `/api/discord/test` hoạt động sạch, chụp và soi `sora_pc_upgrade_nowplaying.png` (thanh Lyric Offset + nút Sidebar Sora Cloud), `sora_pc_upgrade_settings.png` (Card 1 Sora Cloud + Google 1 chạm), `sora_pc_upgrade_discord.png` (badge + nút Kiểm tra).
  - **Chưa phát hành**: Giữ nguyên `version.json` (`1.7.0`), `mobile/app/Cargo.toml` (`0.3.0`), chưa đẩy sang `E:\Spotube_released` theo chốt chặn `AGENTS.md`.

### Sửa triệt để lỗi treo phát nhạc trên Sora PC (Discord IPC Deadlock & Audio Stream Hardening) (`2026-12-14 06:49 (+07:00)`)

- **Nguyên nhân gốc đã được chứng minh trực tiếp (không phải do mạng nhà)**:
  - Trên máy có chạy Discord Desktop (`\\.\pipe\discord-ipc-0`), quá trình handshake `OP_HANDSHAKE` trong `backend/discord_rpc.py` gọi `fh.read(8)` đồng bộ **không có timeout** trong khi vẫn giữ `self._lock`, khiến `_worker_loop` bị treo 8–90+ giây; đồng thời nhánh `if now < next_retry and not dirty: continue` bỏ qua thời gian chờ retry mỗi khi có cập nhật trạng thái phát.
  - Ở `backend/server.py`, `@app.post("/api/state")` trước đây khai báo `async def` chạy trực tiếp trên event loop đơn luồng của `uvicorn`, gọi `discord_rpc.configure(...)` mỗi khi đổi bài / `scheduleSaveState()` -> kẹt chờ `discord_rpc._lock` -> **đóng băng toàn bộ máy chủ cục bộ `127.0.0.1:14820`** (đo thực tế `/api/discord/status` mất `4.021s`, `/api/health` và `/static/styles.css` timeout để lại socket `CloseWait`).
  - Lỗi phụ góp phần: `backend/audio_engine.py` khóa toàn bộ `prewarm`/`prefetch`/`/api/stream` sau một `ydl_lock` dùng chung và dùng `filesize_approx` gây `RuntimeError: Response content shorter than Content-Length`; `E:\Spotube\backend\server.py` v1.7.0 thiếu `open_range()` kiểm tra byte đầu trước khi trả HTTP `200`/`206` và dùng `BaseHTTPMiddleware`; `main.py` không lọc log `ConnectionResetError: [WinError 10054]` từ `ProactorEventLoop`; `frontend/app.js` tự retry `?refresh=1` cả khi bài đã cache và không giới hạn số lần bỏ qua bài liên tiếp.
- **Khắc phục toàn diện (giữ nguyên `version.json` = `1.7.0` & chưa phát hành `Spotube_released` theo `AGENTS.md`)**:
  - **`backend/discord_rpc.py`**: Cài đặt `_WinNamedPipe` Overlapped I/O (`FILE_FLAG_OVERLAPPED` + `CancelIoEx`, timeout cứng `2.0s`); tách toàn bộ kết nối/gửi/đóng pipe ra ngoài `self._lock`; biến `configure()` thành no-op khi `enabled` và `client_id` không đổi; áp dụng backoff `15s → 30s → 60s` vô điều kiện kể cả khi `dirty=True`; `shutdown()` `join(timeout=0.05)`.
  - **`backend/server.py`**: Thay `BaseHTTPMiddleware` bằng pure ASGI `_CacheControlMiddleware`; chuyển `POST /api/state` sang hàm đồng bộ `def update_state(body: dict[str, Any] = Body(...))`; chuẩn hóa `api_stream` dùng `audio_engine.open_range(...)` và cập nhật `Content-Length` / `Content-Range` sau khi probe xong upstream.
  - **`backend/audio_engine.py` & `backend/lyrics_service.py`**: Dùng instance `yt_dlp.YoutubeDL` theo từng thread (`threading.local()`), tắt log nhiễu fallback qua `_NullYdlLogger`, bỏ dùng `filesize_approx` làm `content_length`, đồng bộ `orig_si` từ `Content-Range`, cache `cache_stats()` `4.0s` (tự làm mới khi tải/xóa cache), và ưu tiên `android_music` trước `None` trong `_extract_yt_json3_subs`.
  - **`main.py` & `frontend/app.js`**: Bổ sung `_trim_log_if_large()` xoay vòng `sora.log` khi >5 MB và `loop_factory` bỏ qua `WinError 10054` trên `ProactorEventLoop`; thêm circuit breaker `consecutiveErrors >= 3` trên `DualDeckEngine`, khôi phục lỗi non-`AbortError` trong `loadAndPlay()`, thử phát lại từ cache trước khi ép `?refresh=1`, chống gọi trùng `handleStreamError()`, và thêm cờ `prefetchPollInFlight` cho polling `/api/prefetch/status`.
- **Kiểm chứng thực tế**:
  - Regression unit/integration tests (`tests/test_pc_playback_stability.py` + suite sẵn có): **16/16 pass trong `1.197s`** (kiểm chứng pipe treo không block API `< 0.1s`, `POST /api/state` đồng bộ không block `/api/health`, pure ASGI middleware, HTTP `502` khi `open_range` rỗng, `filesize_approx` không lọt vào `content_length`, `cache_stats` TTL, và Rust `.pyd` + `FAST_ANYTHING_DISABLE=1`).
  - Đồng bộ có chọn lọc lên `E:\Spotube` (giữ nguyên 100% `data/state.json` 69 bài & `version.json` `1.7.0`), chạy live `E:\Spotube\Sora.exe` song song với Discord Desktop (`\\.\pipe\discord-ipc-0`): stress test **0 lỗi/0 timeout**, `/api/discord/status` & presence giảm từ **`4.021s–90s`** xuống **`0.8ms–19.3ms`**, `/api/health` 20x đạt `min=0.9ms p99=22.9ms` (`max=54.2ms` khi tải 16 luồng đồng thời kèm stream YouTube chưa cache), `/api/stream` trả HTTP `206` chính xác (`content-length: 3433755`), `sora.log` **0** `WinError 10054` / `Response content shorter than Content-Length`.
  - Kiểm chứng tương tác & thị giác trên cửa sổ `Sora.exe` thực tế: bấm Phát (`Harvey`) và chuyển bài kế tiếp (`What Once Was`, tiến độ đạt `00:04 / 04:15`, lyric đồng bộ, buffer nạp trước mượt mà, `Next Ready • 0ms`), rồi tạm dừng sạch.

### Ra mắt Tài khoản Sora Cloud (Email + Google 1 chạm) & phát hành Sora Mobile v0.3.0 (`versionCode = 4`) (`2026-12-13 23:46 (+07:00)`)

- **Hạ tầng Firebase Cloud (`sora-vibe-cloud`, Spark Free Tier)**:
  - Kích hoạt Firebase Authentication (**Email/Password** + **Google Sign-In**) và Cloud Firestore (`asia-southeast1`), cấu hình [`.firebaserc`](.firebaserc), [`firebase.json`](firebase.json), [`firestore.rules`](firestore.rules) và [`firestore.indexes.json`](firestore.indexes.json) (quy tắc owner-only nghiêm ngặt cho `users/{uid}` và `users/{uid}/sync/{section}` với giới hạn payload `<= 400,000` bytes).
  - Đăng ký app Android `app.soravibe.mobile` kèm SHA-1 `1aad3c31ea6fc6a924fa8992ce69f88fca1a3610`, bật **Custom URI scheme** cho Android OAuth client `254750877725-3ku2fs1uooku9o35cqbe7miiuf9bdh08` và xác nhận OAuth Audience ở trạng thái **In production** (scopes `openid email profile`, không giới hạn 100 người dùng).
- **Đồng bộ & Tài khoản Sora Cloud (`mobile/src/sync.rs`, `sora_cloud.rs`, `google_oauth.rs`, `GoogleOAuthActivity.java`, `lib.rs`)**:
  - Thêm `mobile/src/sync.rs` (schema v1, gộp union không mất dữ liệu từ chế độ Khách sang Sora Cloud cho thư viện yêu thích, playlist, album/nghệ sĩ đã lưu, lịch sử nghe & phiên thống kê, LWW cài đặt giao diện/EQ/DSP/tốc độ/dịch lyric/`endless`, kẹp kích thước payload an toàn ở `380 KiB`; giữ riêng `queue`, `offline`, `desktop_url` và toàn bộ nhạc tải offline trên từng thiết bị).
  - Thêm client REST Firebase Auth + Firestore (`sora_cloud.rs`) không phụ thuộc crate ngoài mới (đăng ký, đăng nhập, đổi tên hiển thị, gửi email đặt lại mật khẩu, xóa vĩnh viễn tài khoản kèm 3 sync sub-docs, gia hạn token tự động, thông báo lỗi tiếng Việt).
  - Triển khai đăng nhập Google 1 chạm qua Chrome Custom Tab (`GoogleOAuthActivity.java` + `google_oauth.rs` PKCE `S256` + `accounts:signInWithIdp` qua Android/JNI), kết nối auto-sync debounced `2.5s` và đánh thức vòng lặp UI tức thì trong `mobile/app/src/lib.rs`.
- **Giao diện Tài khoản & Điểm truy cập (`account.slint`, `settings.slint`, `sora.slint`)**:
  - Tạo trang toàn màn hình [`account.slint`](mobile/app/ui/account.slint) (`page == 14`, ẩn Mini-Player và Bottom Nav): chuyển đổi Đăng nhập / Đăng ký, Quên mật khẩu, ngăn cách `— hoặc —` + thẻ nổi bật **Tiếp tục với Google (Mở nhanh qua Chrome)**, hồ sơ avatar chữ cái đầu, nút **Đồng bộ ngay**, đổi tên hiển thị và **Xóa tài khoản** 2 bước giữ nguyên nhạc offline.
  - Bổ sung nút Avatar tròn trên thanh tiêu đề chính ([`sora.slint`](mobile/app/ui/sora.slint)) và nâng cấp Card 1 [`settings.slint`](mobile/app/ui/settings.slint) thành **Tài khoản Sora Cloud** (giữ phần nhập phiên YouTube Music thu gọn làm tùy chọn nâng cao).
- **Kiểm chứng thực tế**:
  - Rust unit tests: `sora-mobile-core` **32/32 pass** (`14` lib + `4` downloads + `5` lyrics_parity + `9` queue_parity), `sora-mobile` desktop `--lib` **34/34 pass** (bao gồm `sora_cloud::tests` & `google_oauth::tests`).
  - Máy ảo `Yuna_API35` (Android 15): kiểm chứng trực tiếp đăng ký Email/Mật khẩu + đồng bộ Cloud đầu tiên, đổi tên (`Sora Tester` → `Sora Renamed`), đăng xuất vẫn giữ nguyên bài offline (`A Orca Queue Alpha`), đăng nhập lại khôi phục chuẩn tên & trạng thái đồng bộ, xác nhận xóa tài khoản 2 bước dọn sạch tài khoản thử, và **Tiếp tục với Google** mở mượt Chrome Custom Tab tới màn hình Google OAuth chính thức (0 lỗi `Error 400`, 0 cảnh báo trình duyệt không an toàn, `logcat` 0 crash).
  - Đóng gói & phát hành **Sora Mobile `v0.3.0` (`versionCode = 4`)** lên `nguyenhoanthien555-collab/Spotube_released` (`2cbd09f`, giữ nguyên Sora PC `v1.7.0`): `Sora-Android-ARM64.apk` (`14,193,284` bytes, SHA-256 `3c83c535d607ea148946cc50463e4a870c82ddf65565749256a0103d4fcd77b0`, `arm64-v8a`, `0` `__hash_memory`, ký `SHA-1: 1aad3c31ea6fc6a924fa8992ce69f88fca1a3610`); xác minh GitHub Raw `mobile_version.json` & `HEAD Sora-Android-ARM64.apk` trả HTTP `200`.

### Sửa triệt để lỗi `MediaPlayer error (1, -1004)` & phát hành Sora Mobile v0.2.1 (`versionCode = 3`) (`2026-12-13 22:20 (+07:00)`)

- **Chẩn đoán chính xác nguyên nhân gốc trên Android 15 & luồng YouTube**:
  - Qua kiểm tra `logcat` sống (`MediaHTTPConnection: unexpected end of stream` tại đúng byte `1,048,576`, `NuCachedSource2: source returned error -1010`, `MPEG4Extractor: i/o error` → `MediaPlayer error (1, -1004)`) và probe trực tiếp các endpoint InnerTube, phát hiện YouTube áp tường **GVS PO-Token HTTP 403** đúng tại mốc **1 MB (`1,048,576 B` ≈ 54–60s)** đối với `ANDROID_VR` (`1.60.19`) và `IOS` (`20.10.4`), trong khi hàm `probe_stream_readable()` cũ chỉ đọc `bytes=0-1023` nên bỏ lọt stream bị khóa sau 1 MB.
  - Ngoài ra, `stream_proxy.rs` còn 3 lỗi làm đứt stream: (1) thoát sớm khỏi vòng retry khi đọc body lỗi, (2) nhánh bắt 403/404/410 chưa bắt `ureq::Error::StatusCode`, và (3) lưu cache chunk bị trả thiếu từ upstream khiến `offset_in_chunk >= chunk.len()` ngắt kết nối TCP sớm (`unexpected EOF`).
- **Khắc phục toàn diện trên Sora Mobile (`v0.2.1`, giữ nguyên Sora PC `v1.7.0`)**:
  - **`mobile/app/src/stream_resolver.rs`**: Đưa `VISIONOS` (`0.1`, `X-YouTube-Client-Name: 101`, kèm `visitorData` tươi lấy/cache qua `/youtubei/v1/visitor_id`) lên client ưu tiên số 1 (kiểm chứng HTTP `206` thông suốt từ byte `0` tới `EOF` trên các bài hát gặp lỗi); nâng `ANDROID_VR` lên `1.65.10` và `ANDROID_MUSIC` lên `8.12.53`; nâng cấp `probe_stream_readable()` kiểm tra thẳng tại `GVS_WALL_PROBE_OFFSET = 1_048_576`; luôn xếp fallback MP4 (`formats` / `itag=18`) ở cuối danh sách ứng viên; bổ sung `resolve_matching_length()` giữ nguyên `content_length` khi đổi URL giữa bài.
  - **`mobile/app/src/stream_proxy.rs`**: Tăng timeout upstream (`6s/12s/25s`), viết lại `fetch_upstream_range()` ghép nối tối đa 16 sub-range bảo đảm trả đủ `expected_len` byte (không bao giờ cache chunk cụt), sửa retry 3 lần + fast-fail cho `ureq::Error::StatusCode(403|404|410)`, dùng `resolve_matching_length()` khi khôi phục chunk giữa bài, tách `direct_http_agent()` (`proxy(None)`) cho loopback, chống đua tải trùng bằng `InFlightGuard`, và đặt `MAX_ACTIVE_STREAMS = 4`.
  - **`mobile/app/src/player.rs`, `SoraAudioPlayer.java`, `mobile/app/src/lib.rs`**: Sửa race điều kiện hủy phát trong `Drop for PlatformPlayer` (gọi `SoraAudioPlayer.release()` trước `stream_proxy::cancel_url()`), kẹp `pendingSeekMs` an toàn bằng `SEEK_CLOSEST_SYNC` trong Java, nâng cấp `try_mid_song_recover()` 3 tầng (đổi client qua proxy → phát HTTPS trực tiếp bỏ proxy → khởi động lại từ `0:00`), dừng service khi bật Offline mode, và hiển thị thông báo tiếng Việt thân thiện cho `-1004`.
  - **`mobile/app/src/google_oauth.rs` & `mobile/src/updater.rs`**: Hoàn thiện và unit-test sẵn module Google OAuth 2.0 PKCE (`S256`, RFC 8252 qua Chrome) + YouTube Data API v3 (`fetch_channel_name`, `fetch_playlists`, `fetch_liked_songs`, `fetch_playlist_items`, `rate_video`), sẵn sàng bật trong `v0.3.0` ngay khi có Android OAuth Client ID cho `app.soravibe.mobile`.
- **Kiểm chứng thực tế**:
  - Rust unit tests: `sora-mobile-core` **27/27 pass**, `sora-mobile` desktop `--lib` **28/28 pass** (gồm `stream_resolver::tests::visionos_is_primary_client_with_header_101`, `stream_proxy::tests::proxy_serves_multi_chunk_stream_and_assembles_short_upstream_reads`, và 2 tests `google_oauth::tests`).
  - Emulator `Yuna_API35` (Android 15): phát `Kẻ Say Tình 3` liên tục **>70 giây** vượt mốc `1 MB` đạt `1:10 / 4:33`, Seek + Rapid Next ×3 chuyển sang `Thành Đô` (`0:08 / 5:02`), tab sang Android Settings `26s` tiếp tục phát lên `0:39 / 5:02`; `logcat` ghi nhận **`NuCachedSource2: caching reached eos.`** cả 2 track và **0** lỗi `-1004`, **0** `MPEG4Extractor: i/o error`, **0** `unexpected end of stream`, **0** crash.
  - Đóng gói & phát hành **Sora Mobile `v0.2.1` (`versionCode = 3`)** lên `nguyenhoanthien555-collab/Spotube_released` (`27483ad`): `Sora-Android-ARM64.apk` (`13,750,916` bytes, SHA-256 `2f502abc37c4294b7d9c196affbcede25b88a46269d8fa7b05b7c8ad3ce4ddb4`, `arm64-v8a`, **0** `__hash_memory`, ký `CN=Android Debug`), xác minh GitHub Raw `mobile_version.json` & `HEAD Sora-Android-ARM64.apk` đều trả HTTP `200`.

### Phát hành Sora Mobile v0.2.0 (`versionCode = 2`) qua Self-Updater (`2026-12-13 21:15 (+07:00)`)

- **Nâng phiên bản Sora Mobile (`v0.1.0` → `v0.2.0`, `versionCode = 2`)** trong `mobile/app/Cargo.toml`, `mobile/app/Cargo.lock` và `mobile/app/android/AndroidManifest.xml` (giữ nguyên hoàn toàn Sora PC `v1.7.0` tại `version.json` / `Spotube_released/version.json`).
- **Đóng gói & phát hành lên `Spotube_released` (`958d6d2`)**:
  - Build & ký ARM64 `Sora-Android-ARM64.apk` (`13,746,820` bytes, SHA-256 `1172ea10be1b9a9478b910a866bbf8348195fcc5daa082e0ed0ec26b19dc57b1`, cùng chứng chỉ `CN=Android Debug` để app trên điện thoại tự cập nhật trực tiếp).
  - Xuất bản `mobile_version.json` (`version: "0.2.0"`, `versionCode: 2`) và `Sora-Android-ARM64.apk` lên `nguyenhoanthien555-collab/Spotube_released` nhánh `main`.
  - Xác minh sống GitHub Raw đều trả HTTP `200` (`mobile_version.json` đọc chuẩn tiếng Việt, `HEAD Sora-Android-ARM64.apk` khớp `Content-Length: 13746820`), `llvm-nm -u` báo **0** ký hiệu thiếu `__hash_memory`, `sora-mobile-core` **27/27 pass**.

### Sửa triệt để lỗi dừng nhạc khi chạy nền & Nâng cấp nhập phiên YouTube Music Mobile (`2026-12-13 20:01 (+07:00)`)

- **Giải quyết dứt điểm lỗi tab ra ngoài màn hình chính / khóa màn hình làm nhạc tự dừng và không bật lại được**:
  - **Android Foreground Service (`SoraPlaybackService.java`, `AndroidManifest.xml`)**: Đăng ký Foreground Service loại `mediaPlayback` (`FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_MEDIA_PLAYBACK`, `POST_NOTIFICATIONS`), tạo notification điều khiển nhạc chuẩn `Notification.MediaStyle` (`Trước` / `Tạm dừng–Phát tiếp` / `Tiếp`), gắn `MediaSession` hệ thống + `PARTIAL_WAKE_LOCK` có quản lý trạng thái, và chuyển `NativeActivity` sang `launchMode="singleTask"` tránh mở trùng instance khi quay lại từ thanh thông báo. Nhờ đó Android không đóng băng tiến trình hay chặn socket proxy cục bộ khi tab sang app khác.
  - **Non-blocking `SoraAudioPlayer.java` (`prepareAsync` + `AudioFocus` + Watchdog)**: Bọc toàn bộ `android.media.MediaPlayer` trên một `HandlerThread` riêng (`sora-mp-looper`), chuyển sang `prepareAsync()` để không bao giờ treo luồng điều khiển `sora-audio-player` khi đổi bài hoặc mạng chậm, gắn `OnPreparedListener` / `OnErrorListener` / `OnCompletionListener` đầy đủ, xử lý chuẩn `AudioManager.OnAudioFocusChangeListener` (tự nhỏ tiếng khi có thông báo, tự tạm dừng/phát tiếp khi ngắt âm thanh ngắn hạn) và `ACTION_AUDIO_BECOMING_NOISY` (tự tạm dừng khi rút tai nghe), kèm phát hiện ngắt đột ngột / quá hạn `prepare`.
  - **Stream Proxy & Self-Healing Playback (`stream_proxy.rs`, `player.rs`, `lib.rs`)**: Bổ sung cờ hủy tức thì `cancel_url()` khi đổi bài/dừng, giảm timeout phản hồi nhanh (`5s/8s/12s`), ngắt ngay không retry vô ích khi CDN trả HTTP `403/404/410`, và thêm luồng tải trước chunk kế tiếp. Phía `player.rs` và `lib.rs` đồng bộ chuẩn xác nút Play/Pause khi dừng bất ngờ, bổ sung `UI_PLAYBACK_WAKE` + `slint::invoke_from_event_loop` đánh thức app ngay khi có sự kiện nền, tự động re-resolve URL và mở lại đúng mốc thời gian (`play_from(..., resume_ms, true)`) tối đa 2 lần nếu luồng phát đứt/kết thúc sớm giữa bài, và luôn cho phép nút Play khôi phục phát lại nếu engine từng rơi vào trạng thái lỗi.
- **Nhập phiên YouTube Music không bị Google chặn WebView (`ImportSessionActivity.java`, `ytm_auth.rs`, `settings.slint`)**:
  - Thay thế `YtmLoginActivity` (bị Google chặn đăng nhập trong Android WebView) bằng **`ImportSessionActivity.java`** sử dụng bộ chọn tệp hệ thống Android Storage Access Framework (`ACTION_OPEN_DOCUMENT`) để chọn trực tiếp tệp `ytmusic_session.json` / `.txt` từ Sora PC hoặc trình duyệt.
  - Thêm bộ phân tích thông minh `parse_session_input` trong `ytm_auth.rs` + ô dán thu gọn trong Settings Card 1 (hỗ trợ JSON `ytmusic_session.json`, lệnh `Copy as cURL` từ DevTools, header `Cookie:`, và chuỗi cookie thô có `SAPISID` / `__Secure-3PAPISID`).
- **Kiểm chứng thực tế**:
  - Rust unit tests: `sora-mobile-core` **27/27 pass**, `sora-mobile` desktop `--lib` **23/23 pass** (gồm `ytm_auth::tests::parses_json_curl_header_and_raw_cookies`, `stream_proxy::tests::cancel_url_marks_entry_cancelled_and_removes_token`, `player::tests::coalesce_commands_*`, `player::tests::remote_command_queue_*`).
  - Kiểm thử sống trên emulator `Yuna_API35` (Android 15, API 35): xác nhận `Settings` Card 1 (`Chọn tệp phiên` mở Android SAF Document Picker, `Dán cookie` mở ô dán inline); phát nhạc YouTube Music và tab ra Home / chuyển sang Android `Settings` liên tục **>62 giây** (tiến trình đạt `1:03 / 4:33`, `SoraPlaybackService` duy trì `isForeground=true foregroundId=4101 types=0x00000002`, `NuPlayer state(5)` không gián đoạn); hiển thị thẻ điều khiển nhạc Android 15 MediaStyle trên thanh thông báo; test `KEYCODE_MEDIA_NEXT` khi đang ở nền tự chuyển sang `NGƯỜI DƯNG`; quay lại app với `LaunchState: HOT`, thử Tạm dừng → 5s → Phát tiếp → Next nhanh 3 bài liên tiếp mượt mà, **0** lỗi `AndroidRuntime:E`.
  - Đóng gói & ký lại APK ARM64 cho điện thoại thật tại `mobile/app/target/deliverables/Sora-Android-ARM64.apk` (`13,746,820` bytes): xác nhận `aapt2 dump badging` (`arm64-v8a`, `minSdkVersion: 26`, `targetSdkVersion: 35`, `.SoraPlaybackService`, `.ImportSessionActivity`, `singleTask`), `llvm-nm -u` (**0** ký hiệu thiếu `__hash_memory`), và `apksigner verify` hợp lệ (cùng khóa debug cert để cài đè giữ dữ liệu).

### Đăng nhập Google / YouTube Music độc lập, sửa lỗi đứt nhạc giữa bài & tinh gọn UI/Hiệu năng Mobile (`2026-12-13 17:40 (+07:00)`)

- **Sửa triệt để lỗi `Java exception was thrown` & đứt nhạc giữa bài**:
  - **`mobile/app/src/stream_proxy.rs`**: Gỡ bỏ `write_timeout(20s)` trên TCP loopback proxy (`set_write_timeout(None)`) vì Android `MediaPlayer` (`NuCachedSource2`) tạm ngưng đọc socket 60–120s khi phát từ bộ nhớ đệm; bổ sung `write_all_retry` / `write_slice_chunked` theo gói 16 KB, tăng cache lên 32 chunk với cơ chế đuổi chunk xa nhất, retry upstream 4 lần có backoff, và tự động `stream_resolver::resolve(..., true)` khi URL stream hết hạn hoặc lỗi giữa chừng.
  - **`mobile/app/src/player.rs` & `AndroidManifest.xml`**: Thêm `describe_jni_error` đọc thông báo Java exception thực từ `exception_occurred().toString()`, bật `WAKE_LOCK` + `setWakeMode(PARTIAL_WAKE_LOCK)`, xử lý an toàn `IllegalStateException` thoáng qua trong `position()` (trả `Update::Unchanged` thay vì hủy phát) và bọc an toàn `PlaybackParams`.
  - **`mobile/app/src/lib.rs`**: Luôn dẫn cả stream đã cache qua `stream_proxy::register`, và tự động làm mới luồng phát 1 lần nếu xảy ra lỗi lúc mở bài.
- **Tách riêng hoàn toàn khỏi Sora PC & Đăng nhập Google / YouTube Music trực tiếp trên Android**:
  - **Android WebView (`YtmLoginActivity.java`)**: Mở màn hình đăng nhập Google / `music.youtube.com` native ngay trong app (loại bỏ `; wv` User-Agent để Google cho phép đăng nhập), tự thu cookie `__Secure-3PAPISID`/`SAPISID`, hỗ trợ đăng xuất xóa sạch WebView cookie.
  - **Rust `ytm_auth.rs` & `youtube.rs`**: Cài đặt SHA-1 thuần Rust (RFC 3174, không thêm crate mới giữ nguyên `Cargo.lock`), ký `SAPISIDHASH`, lưu bền vững `ytm_session.json`, xác minh tài khoản `account/account_menu`, đồng bộ `FEmusic_liked_videos`, playlists/albums/artists và tim 2 chiều `like/like` / `like/removelike`.
  - Bỏ tự động kết nối Sora PC và bỏ danh mục Kevin MacLeod khỏi trang `Khám phá` khi YouTube Music đã tải; tách giao diện Mobile không còn card ghép nối PC.
- **Tinh gọn giao diện (Declutter) & tối ưu 60 FPS cuộn/vuốt ngang**:
  - **Settings (`mobile/app/ui/settings.slint` & `controls.slint`)**: Gọn thành 4 card rõ ràng (**Tài khoản YouTube Music**, **Giao diện & Hình nền** với lưới danh mục 2×3, **Âm thanh & Phát nhạc** dùng `ToggleSwitch` + EQ 10 dải / Hiệu ứng nâng cao thu gọn, **Lưu trữ & Cập nhật**), thay icon mở rộng bằng vector SVG.
  - **Home, TrackRow, Hub & Now Playing (`mobile/app/ui/sora.slint`)**: Gỡ pill `"Instant"`, gỡ nút lồng trên thẻ `Khám phá` (chỉ còn 1 `TouchArea` mỗi thẻ để vuốt ngang mượt), thay `TrackRow` sang icon không viền bỏ animation từng dòng, thiết kế lại **Now Playing** toàn màn hình với tab `[Nhạc | Lời]` ẩn Mini-Player/Bottom Nav, khóa trục ngang trên toàn bộ `ScrollView` (`horizontal-scrollbar-policy: always-off`), giới hạn giải mã ảnh `256px` cover / `720px` wallpaper (`cover_cache.rs`) và chỉ tick `viz_phase` tại trang Now Playing (tối đa 4 ảnh/tick).
- **Kiểm chứng thực tế**:
  - `sora-mobile-core`: 27/27 unit tests pass; `sora-mobile` desktop `--lib`: 19/19 unit tests pass (gồm `ytm_auth::tests` và `stream_proxy::tests`).
  - Cài và kiểm thử trực tiếp bản release `x86_64` trên emulator `Yuna_API35`: kiểm chứng `Home` (nhạc YTM, vuốt ngang carousel `Khám phá`), `YtmLoginActivity` mở trang đăng nhập Google, `Now Playing` (`Nhạc` + `Lời`), `Settings` 4 card, và phát trực tiếp `Kẻ Say Tình 3` / `Cứ Đi Rồi Sẽ Đến` liên tục **>35 giây** (`NuPlayer state(5)`, `AudioTrack 44100 Hz`), 0 crash `AndroidRuntime:E` / `IllegalStateException`.
  - Build & ký thành công bản **ARM64** cho điện thoại thật (`mobile/app/target/deliverables/Sora-Android-ARM64.apk`, `13,705,860` bytes), kiểm chứng `aapt2 dump badging` (`arm64-v8a`, `minSdkVersion: 26`, `targetSdkVersion: 35`, `WAKE_LOCK`), `llvm-nm -u` (không thiếu `__hash_memory`), `apksigner verify` hợp lệ.

### Nâng cấp Sora Mobile độc lập, Audio Pro DSP, Stream Proxy, UI/Animations & Self-Updater (`2026-12-13 16:36 (+07:00)`)

- **Hoạt động độc lập đầy đủ không cần Sora PC (PC Parity)**:
  - **Home & Khám phá**: Tự động nạp bảng tin công khai `YouTube Music` (`FEmusic_home` / `FEmusic_explore` gồm `Tuyển tập nổi bật` và `Khám phá`) gộp mượt với 4 bản nhạc tích hợp sẵn (giữ đúng ràng buộc iOS XCTest).
  - **Tìm kiếm & Bộ sưu tập**: Hỗ trợ tìm trực tiếp bài hát, `Album`, `Nghệ sĩ`, `Playlist` trên YouTube Music; nâng cấp tab `YouTube` sang bộ lọc Music Videos tốc độ cao (loại bỏ việc tải 24 trang HTML watch), làm sạch URL thumbnail `i.ytimg.com`, lưu lịch sử tìm kiếm theo thiết bị và nút xóa nhanh `×`.
  - **Phát & Tải trực tuyến tốc độ cao (`stream_resolver.rs` + `stream_proxy.rs`)**: Giải mã stream âm thanh trực tiếp qua InnerTube (`ANDROID_VR` → `IOS` → `ANDROID_MUSIC` → `TVHTML5`), kèm proxy HTTP loopback `127.0.0.1` chia đoạn `Range` 512 KB (giải quyết tình trạng YouTube bóp băng thông GET không Range làm `NuPlayer` treo 47s → phát âm thanh chỉ sau ~2,8s; đồng bộ chunked Range cho nút `Tải bài` và `Đã tải`).
  - **Thư viện cục bộ (`OnDeviceLibrary` — `mobile/src/library.rs`)**: Lưu trữ độc lập bài hát yêu thích (`♡`), tạo/sửa/xóa playlist `mobpl_*`, album/nghệ sĩ đã lưu ngay trên thiết bị, tự động gộp với Sora PC nếu ghép nối.
  - **Lời bài hát & Dịch (`mobile/app/src/lyrics.rs`)**: Tra cứu LRCLIB theo tên/nghệ sĩ đã chuẩn hóa, fallback điểm số, dịch lời (Google GTX → MyMemory fallback + bộ chuyển tự Romaji/Hangul offline).
- **Đồ họa, Hub Bento, Animations & Cuộn mượt**:
  - Bổ sung 20 icon SVG vector trong `mobile/app/ui/icons/`, hiệu ứng nền `ambient-color` toàn màn hình từ ảnh bìa (`x: 0px; y: 0px`), gallery **Anime / Japanese** (`Dreamxiety`, `Melu-chan`, `Kourihase`...), `VisualizerBars`, `PlayingMiniBars`, hiệu ứng chuyển mượt `ease-out`, và thiết kế lại Hub **Thư viện** dạng lưới Bento 2×2 + mục `Trên thiết bị`.
  - Khắc phục triệt để lỗi giật/khóa cuộn: thay `ScrollView` lồng ngang trong `Settings` bằng `Flickable` khóa trục ngang (`content-height: self.height`), gỡ ràng buộc `content-y` phản ứng trên `ListView` Search, gom lệnh `Command::Load` trong `player.rs`, và cập nhật ảnh bìa có chủ đích (`patch_cover_rows`) thay vì dựng lại toàn bộ `VecModel`.
- **Audio Pro Studio & In-App Self-Updater**:
  - Bổ sung EQ 10 dải + presets, Bass Boost, Reverb, Crossfade, Chuẩn hóa âm lượng, Visualizer trong `Settings` và kết nối JNI Android (`Equalizer`, `BassBoost`, `PresetReverb`, `LoudnessEnhancer`, dual-deck crossfade trong `player.rs`).
  - Tích hợp kiểm tra cập nhật GitHub (`mobile/src/updater.rs`, `app_updater.rs`, `UpdateFileProvider.java`, `AndroidManifest.xml`), kiểm tra SHA-256 và gói cài APK trực tiếp trên Android.
- **Kiểm chứng thực tế & Dọn dẹp**:
  - Sửa lỗi link NDK (`NDK 30.0.16248370` cung cấp `_ZNSt6__ndk113__hash_memoryEPKvm` khớp `libskia.a`), build & ký thành công release APK `x86_64-linux-android` và pass `cargo check --release --locked --target aarch64-linux-android`.
  - Chạy và kiểm chứng trực quan + `dumpsys audio` / `logcat` trên emulator `Yuna_API35` (`1080x2400`): xác nhận Home, Search mượt không snap-back, YouTube tab đủ thumbnail, phát trực tiếp `Lovers Rock` (`MediaPlayer state:started`, 44.1 kHz stereo), tải xuống vào `Đã tải` và phát lại khi bật `Offline`, đổi theme/Anime Wallpaper (`Dreamxiety`), thử nghiệm 10-band EQ, kiểm tra nút `Kiểm tra cập nhật` GitHub và 0 crash `AndroidRuntime:E`.
  - Dọn các thư mục Rust `debug`/`scratch` cũ, giải phóng ~24,7 GB trên ổ `C:` (từ 8,74 GB lên 33,4 GB trống); giữ nguyên `mobile/app/Cargo.lock` cho workflow CI iOS trên macOS và giữ nguyên `version.json` / `E:\Spotube_released` theo quy tắc phát hành.

### Mini Wrapped trên điện thoại (`2026-12-13 10:26 (+07:00)`)

- **Thư viện → Thống kê** có bộ lọc 7 ngày, 30 ngày và toàn bộ, thời lượng nghe, lượt phát, chuỗi ngày, khung giờ, biểu đồ và xếp hạng. Có thể phát lại bài từ xếp hạng hoặc xóa thống kê sau khi xác nhận. Dữ liệu thống kê lưu theo thiết bị và được ghi trên luồng nền.
- Đã thử trên Android trong Orca với “Lovers Rock” và “Cigarettes out the Window”. Sau hai lượt nghe, Mini Wrapped hiển thị 21 giây, 2 bài và 1 nghệ sĩ. Kéo thanh tua lúc tạm dừng giữ nguyên số giây nghe. Đã kiểm tra dữ liệu sau khi cài lại, ba bộ lọc, phát lại từ bảng xếp hạng, cuộn ở 329 dp, hủy rồi xác nhận xóa thống kê thử. Thư viện đã tải vẫn hiện đầy đủ. Đạt 21 kiểm thử lõi Rust và kiểm tra kiểu bộ ghi cho iPhone ARM64.
- Ba thao tác tải, phát offline sau mở lại, và phát tiếp khi về Home đã qua kiểm thử trên iPhone 16 Simulator ở bản `55d2887`. [Kết quả iOS](https://github.com/nguyenhoanthien555-collab/spotube-vibe/actions/runs/49059759382)

### Dừng tìm kiếm cũ khi nhập từ khóa mới (`2026-12-13 10:12 (+07:00)`)

- Khi nhập từ khóa khác hoặc đổi nguồn, Search đánh dấu truy vấn trước là hết hiệu lực. Yêu cầu đang chờ sẽ bỏ qua phần phân tích và các luồng kiểm tra thể loại YouTube ngừng mở thêm trang. Kết quả chỉ được đưa vào giao diện nếu truy vấn vẫn là truy vấn đang mở.
- Trên APK Android trong Orca, đã đổi từ truy vấn hướng dẫn Python sang “Lovers Rock TV Girl”, rồi chuyển nhanh qua YouTube Music, YouTube và Trong Sora. Kết quả cuối giữ đúng bài MP3 và phát được. Tìm lại hướng dẫn Python ở tab YouTube trả danh sách trống. Đạt 8 kiểm thử ứng dụng Rust.

### Phiên phát nhạc của iOS (`2026-12-13 10:06 (+07:00)`)

- iOS cấu hình phiên `AVAudioSession` cho nhạc và bật chế độ âm thanh nền. App kích hoạt phiên khi bắt đầu phát hoặc tiếp tục, và báo lỗi nguồn nhạc nếu AVPlayer trả trạng thái thất bại.
- Đã kiểm tra kiểu cho trình phát trên đích Rust `aarch64-apple-ios` và chạy 20 kiểm thử lõi. Bài kiểm thử iPhone Simulator đo tiến độ bài đã lưu trước khi về Home và sau khi mở lại app. Luồng hẹn giờ Android đã được kiểm tra thêm khi app ở nền, xác nhận MediaPlayer vẫn phát trước hạn và tạm dừng đúng hạn mà tiến trình không khởi động lại.

### Hẹn giờ tắt nhạc trong Now Playing (`2026-12-13 10:01 (+07:00)`)

- Thêm các mốc 15, 30, 45 và 60 phút, số phút tùy chỉnh từ 1 đến 360, đếm ngược và nút hủy. Chế độ theo phút giảm âm lượng trong 8 giây cuối. Chế độ **Hết bài hiện tại** được xử lý trước Lặp và Auto-Radio.
- Trên APK Android trong Orca, phát “Lovers Rock” đã tải, thử hủy hẹn giờ 15 phút, hẹn một phút và xác nhận MediaPlayer tạm dừng đúng hạn. Bấm phát lại tiếp tục ở vị trí đã dừng. Đã thử riêng **Hết bài hiện tại** khi bật Lặp một bài và kiểm tra luồng quay lại từ Settings ở 329 dp.
- Đạt 20 kiểm thử lõi Rust, gồm giới hạn số phút và tỉ lệ giảm âm lượng. Đã thêm bước mở, đặt và hủy hẹn giờ vào bài kiểm thử giao diện iPhone Simulator.

### Thích và bỏ thích trong Now Playing (`2026-12-13 09:47 (+07:00)`)

- Điện thoại dùng cùng trạng thái thích bài của Sora PC. Chủ PC cấp quyền thích bài riêng khi bật kết nối. Link chỉ nghe xem được trạng thái và từ chối thao tác sửa. Trạng thái do API lưu riêng khỏi dữ liệu hàng đợi để lần tự lưu giao diện PC không ghi đè thay đổi từ điện thoại.
- Đã thích, mở lại ứng dụng rồi bỏ thích một bài thử trên Android trong Orca. PyWebView của Sora PC hiển thị cùng trạng thái khi lấy lại tiêu điểm và giữ trạng thái qua lần tự lưu. Phần gửi lên YouTube Music dùng phản hồi mô phỏng và dữ liệu PC thử được lưu riêng. Đạt 18 kiểm thử lõi Rust và 8 kiểm thử Python cho bridge/OAuth.

### Mở thẳng ô kết nối nguồn nhạc từ Hub (`2026-12-13 09:34 (+07:00)`)

- **Cài đặt nguồn nhạc** ở thư viện đưa thẳng tới mục **Máy chủ Sora PC**. Nút quay lại đưa về đúng thư viện đang mở. Đã thực hiện kết nối bằng luồng này và thấy hai playlist thử trên bản Android trong Orca.
- Tìm “Lovers Rock” của TV Girl trong YouTube Music. Android báo MediaPlayer 48 kHz đang phát, cửa sổ trên cùng vẫn là Sora và Now Playing hiển thị lời đồng bộ. Tải bài khi đang nghe, xem bài hiện ngay trong Đã tải và phát lại bằng MediaPlayer sau khi tắt Wi-Fi lẫn dữ liệu.

### Căn lại vùng chạm ở Hub và thêm Nghe gần đây (`2026-12-13 09:26 (+07:00)`)

- Hub dùng các biểu tượng của Sora PC cho Playlists, Liked Songs, Albums, Artists và Nhạc trên máy. Hàng điều hướng giữ trọn vùng chạm tới mép phải. Vuốt dọc trong Hub, Search, danh sách bài và Hàng đợi dùng vùng cuộn của từng màn.
- **Nghe gần đây** lưu tối đa 50 bài đã phát trên thiết bị, xếp bài mới nhất trước. Có thể phát từng bài, phát cả danh sách, thêm bài vào Hàng đợi hoặc xóa lịch sử qua bước xác nhận. Bài đã lưu có thể phát lại khi mất mạng.
- Trên APK cuối trong Orca, chạm sát mép phải ở 329 dp mở đúng cả tám mục Hub. Đã kiểm tra danh sách Nhạc trên máy cuộn qua nhiều hàng, giữ nguyên thanh phát, và các danh sách Đã tải, Hàng đợi và Nghe gần đây có dữ liệu. Một lượt cuộn danh sách trên giả lập có trung vị 16,8 ms và khoảng dài nhất 49,4 ms giữa 58 cặp khung hình.
- Trên cùng APK, đã tắt Wi-Fi và dữ liệu, tìm MP3 đã nhập trong Search, phát trong Sora và thấy bài xuất hiện đầu Nghe gần đây. Đã kiểm tra phát tất cả, thêm vào Hàng đợi, hủy và xác nhận xóa danh sách nghe gần đây với dữ liệu thử. Đạt 18 kiểm thử lõi Rust và 7 kiểm thử bridge/OAuth Python.
- Bản iOS trước thay đổi Hub (`7f53057`) đã qua XCTest trên iPhone 16 Simulator, gồm mở rồi đóng bộ chọn tệp, Settings, tải bài và phát offline sau khi mở lại. [Kết quả iOS](https://github.com/nguyenhoanthien555-collab/spotube-vibe/actions/runs/49054361428)

### Ghi hàng đợi trên luồng nền (`2026-12-13 09:10 (+07:00)`)

- Khi đổi bài, sắp xếp hoặc bật chế độ phát, Sora cập nhật giao diện trước và gửi bản mới nhất cho luồng ghi hàng đợi. Tệp vẫn được thay thế nguyên tử. 17 kiểm thử Rust đã đạt, gồm lưu đúng thứ tự và bài đang chọn sau nhiều cập nhật liên tiếp.
- Trên APK Android trong Orca, đã đổi thứ tự, bỏ bài, bật tắt Trộn và Lặp, chọn bài thứ hai rồi đóng và mở lại. Hàng đợi khôi phục đúng bài đang chọn, thứ tự và chế độ lặp.

### Giảm công việc trên luồng giao diện khi cập nhật Thư viện (`2026-12-13 09:01 (+07:00)`)

- Danh sách dùng số byte đã xác thực trong thư viện để cập nhật dung lượng, cùng chỉ mục ID để nhận diện bài đã lưu. Khi làm mới, giao diện không cần đọc lại kích thước từng tệp hoặc duyệt tất cả bài đã lưu cho mỗi hàng.
- Trên APK Android trong Orca, đã nhập 32 tệp WAV, cuộn danh sách khi tệp còn đang được lưu, mở lại app và xác nhận Settings hiển thị đủ 40 bài gồm các bài đã tải trước đó. Một lượt cuộn danh sách ghi nhận trung vị 16,9 ms và khoảng dài nhất 66,5 ms giữa các khung hình. Kết quả chỉ mô tả lượt đo trên giả lập.
- Đã kiểm tra lại album *Who Really Cares* từ YouTube Music, phát và tải “Cigarettes out the Window” qua Sora PC. Tab YouTube trả kết quả nhạc cho “Lovers Rock TV Girl” và danh sách trống cho truy vấn hướng dẫn Python.

### Nhập tệp và phát nhạc trên máy (`2026-12-13 08:52 (+07:00)`)

- **Thư viện → Nhạc trên máy** mở bộ chọn tệp của Android và iOS, nhận nhiều tệp, đọc tên bài và nghệ sĩ khi có, rồi lưu vào thư viện trong phiên đang mở. Một nội dung đã có chỉ giữ một bản theo mã băm của tệp.
- Trên Android 15 trong Orca, đã nhập cùng lúc một MP3 có thông tin bài hát, một WAV và một tệp hỏng. Hai bài hợp lệ hiện ngay, tệp hỏng được báo lỗi, nhập lại không tạo thêm bài. Đã phát bài sau khi tắt Wi-Fi và dữ liệu, kể cả sau khi tạm di chuyển tệp nguồn và khi mở lại app. Đã tìm và phát bài đã nhập từ **Search → Trong Sora** khi thiết bị không có mạng.
- Đạt 16 kiểm thử lõi Rust. Mã bộ chọn iOS đã qua kiểm tra kiểu cho ARM64. Kiểm thử mở và hủy bộ chọn được thêm vào XCTest iPhone Simulator.

### Quản lý playlist cục bộ của PC trên mobile (`2026-12-13 00:46 (+07:00)`)

- Sora PC có tùy chọn cấp quyền sửa playlist cục bộ trong mục **Phát trên điện thoại**. Đã bật và tắt quyền qua Settings trong PyWebView với dữ liệu thử riêng. Liên kết chỉ nghe giữ quyền đọc. Kiểm thử xác nhận máy chủ từ chối ghi với link sai, link đã tắt, dữ liệu quá lớn và yêu cầu gửi trực tiếp ngoài kết nối đã cấp quyền.
- Hub có tạo, đổi tên, bỏ bài và xác nhận xóa playlist cục bộ của PC. Nút **+** trong Now Playing thêm bài hiện tại. Đã xác nhận thao tác tạo và đổi tên, thêm “Romantic Lover”, quay lại thấy bài vừa thêm, rồi bỏ bài và xóa playlist thử ở chiều rộng 329 dp trên Android 15 trong Orca. Hai playlist thử khác vẫn hiện sau khi xóa. Gửi lại cùng yêu cầu tạo trả về cùng playlist. Đạt 15 kiểm thử lõi Rust và 7 kiểm thử Python.

### Gợi ý trong Hàng đợi khi phát từ Search (`2026-12-13 00:29 (+07:00)`)

- Khi chọn một bài từ Search, Sora phát ngay và lấy gợi ý theo cùng API với bản PC. Gợi ý vào cuối Hàng đợi, sau các bài đã thêm bằng nút **+**. Khi chuyển bài, sửa hàng đợi hoặc bật Offline, phản hồi của yêu cầu cũ không thay đổi hàng đợi hiện tại.
- Đã thử “Lovers Rock” trên Android 15 trong Orca. Đã thêm “Romantic Lover” trong lúc chờ, kiểm tra gợi ý xếp sau, đổi thứ tự bằng nút mũi tên, bỏ bài chờ và chuyển sang bài đã tải trước khi phản hồi về. Đã xác nhận Hàng đợi và bài đang chọn được khôi phục sau khi đóng và mở app. Đạt 15 kiểm thử lõi Rust và 6 kiểm thử Python.

### Bộ lọc Search của Sora PC trên mobile (`2026-12-13 00:16 (+07:00)`)

- Tab YouTube Music có bộ lọc Bài hát, Album, Nghệ sĩ và Playlist. Ba bộ lọc bộ sưu tập dùng API của Sora PC. Mở kết quả trong app để phát hoặc tải bài và quay lại đúng truy vấn, đúng bộ lọc. Khi cần kết nối, nút Kết nối PC đưa tới thẳng ô địa chỉ.
- Đã thử trên Android 15 trong Orca với truy vấn “TV Girl”, mở album “Who Really Cares”, nghệ sĩ và playlist rồi phát “Cigarettes out the Window” trong trình phát Sora. Đã kiểm tra bộ lọc và cuộn ở 329 dp. Tab YouTube trả kết quả nhạc cho “Lovers Rock TV Girl” và trả danh sách trống cho truy vấn hướng dẫn Python.
- Đã kiểm tra cuộn sâu, mở playlist rồi quay lại. Kết quả hiện đúng vị trí cũ, chỉ có một ảnh bìa được tải thêm trong lúc mở playlist. Một lượt cuộn trên giả lập ghi nhận trung vị 16,6 ms giữa các khung hình và khoảng dài nhất 36 ms.

### Playlist PC và tải theo nhóm (`2026-12-13 00:06 (+07:00)`)

- Hub mở các bài có nguồn trực tuyến trong playlist lưu trên Sora PC qua Wi-Fi. Chi tiết playlist hiển thị số bài có thể phát trên điện thoại.
- **Tải tất cả** xếp những bài chưa có trong Đã tải. Mỗi bài được thêm vào Đã tải ngay khi tệp đã lưu, kể cả khi mục đó đang mở. Đã kiểm tra trên Android 15 với playlist PC có ba bài trực tuyến và một tệp cục bộ. Cả ba bài tải xong trong cùng phiên và “The Lazy Song” phát khi thiết bị đã tắt Wi-Fi lẫn dữ liệu di động. Đạt 14 kiểm thử Rust và 5 kiểm thử Python.

### Hub và phát trong Sora trên Android (`2026-12-12 23:28 (+07:00)`)

- Thư viện có sáu mục cùng hàng chạm. Thanh dưới chia đều năm mục. Cuộn dọc danh sách và cuộn ngang thẻ Home dùng vùng riêng, thanh phát giữ nguyên vị trí khi danh sách và ảnh bìa cập nhật. Đã mở các mục Hub, Settings và cuộn Search trên Android 15 trong Orca, với giao diện ở cả chiều rộng 329 dp và mặc định.
- Search mở âm thanh từ nguồn Sora ngay trong Now Playing. Khi hai thiết bị cùng Wi-Fi, bật **Settings → Phát trên điện thoại** ở Sora PC rồi nhập địa chỉ trong **Máy chủ Sora PC** trên Android hoặc iOS. Địa chỉ chỉ cấp quyền đọc các API nhạc trong mạng nội bộ và hết hiệu lực khi tắt kết nối ở PC.
- APK ARM64 và x86-64 qua kiểm tra chữ ký và căn chỉnh. Trên Orca, tìm và phát “Lovers Rock” của TV Girl qua nguồn PC, tạm dừng, tua tới 1:32 và tải bài. Bài xuất hiện ngay trong Đã tải và đã phát lại khi Android không có kết nối mạng. Đạt 14 kiểm thử lõi Rust và 4 kiểm thử bridge và OAuth trên Python.
- Bản sửa Hub đã qua XCTest trên iPhone 16 Simulator, gồm Thư viện, Settings và phát bài đã tải. Gói ARM64 cho iPhone đã build, cần ký trước khi cài trên máy thật. [Kết quả iOS](https://github.com/nguyenhoanthien555-collab/spotube-vibe/actions/runs/48997758919)

- **Thời gian hoàn thành**: `2026-12-10 03:58 (+07:00)`

### Lời bài hát trong Now Playing

- Mobile tự lấy lời qua API của Sora PC đã kết nối, dùng đúng độ lệch của bài. Khi phát từ danh mục không kết nối PC, app có thể tìm lời theo tên bài, nghệ sĩ và thời lượng qua LRCLIB. Now Playing có chế độ Synced, Plain, theo dòng đang phát và bấm dòng để tua.
- Orca đã phát âm thanh thật và lấy lời mẫu từ LyricsService của PC. Lời tự cuộn, dòng 65 giây với độ lệch 0,5 giây tua đến vị trí hiển thị 1:04 khi bấm. Đã tải bài, tắt Wi-Fi và dữ liệu di động rồi mở lại Sora để xác nhận âm thanh và lời đã lưu trong hàng đợi vẫn sử dụng được.
- Bản có cả Google và lời đồng bộ đã build cho iPhone ARM64. XCTest iPhone 16 Simulator đạt kiểm tra mở Thư viện, cài đặt, tải và phát Offline. Thao tác đăng nhập Google thật và luồng lời đồng bộ trên iPhone thật chưa được kiểm thử. [Kết quả và gói iOS](https://github.com/nguyenhoanthien555-collab/spotube-vibe/actions/runs/48990582560)

### Đăng nhập Google trên Sora Mobile

- Settings kiểm tra được phiên YouTube Music của Sora PC. Với máy chủ đã bật Google OAuth, Sora Mobile mở màn cấp quyền của Google rồi trở về app để xác nhận; có mã xác nhận dự phòng. Có thể đổi tài khoản và đăng xuất. Google OAuth cấp quyền đọc Playlists và Liked Songs theo tài khoản. Thư viện Albums và Artists của YouTube Music dùng phiên Sora PC như trước.
- Máy chủ Sora cần một OAuth client loại **Web application**, YouTube Data API v3 và URL callback HTTPS đã đăng ký. Cấu hình môi trường `SORA_GOOGLE_CLIENT_ID`, `SORA_GOOGLE_CLIENT_SECRET` và `SORA_GOOGLE_REDIRECT_URI`. URL callback kết thúc bằng `/api/mobile/google/callback`, ví dụ `https://sora.example/api/mobile/google/callback`. Giữ dữ liệu phiên trong thư mục `data/` của dịch vụ, ngoài repo, và cấu hình proxy để bảo vệ dịch vụ Sora. [Cấu hình OAuth của Google](https://developers.google.com/identity/protocols/oauth2/web-server)
- Kiểm thử máy chủ dùng phản hồi Google mô phỏng để xác minh PKCE, mã dùng một lần, phiên gắn đúng điện thoại, lọc nhạc trong Liked Songs và đăng xuất. APK Android đã qua luồng mở trình duyệt hệ thống, bấm Quay lại Sora, giữ phiên sau khi mở lại, mở playlist Google cùng playlist cục bộ PC, lọc nội dung Đã thích và đăng xuất trong Orca. Đã kiểm tra biên dịch phần trình duyệt xác thực iOS ARM64. Chưa có thông tin OAuth của dự án để xác nhận với tài khoản Google thật.

### Đối chiếu Sora Mobile với Sora PC (`2026-12-13`)

| Hạng mục | Kết quả trên mobile |
| --- | --- |
| Home và Search | Đã kiểm tra cuộn Home, chuyển nhanh các nguồn, giữ vị trí khi quay lại kết quả và lọc video YouTube thuộc Music trên Android. Tab YouTube Music lấy album, nghệ sĩ và playlist từ nguồn Sora PC. |
| Phát trực tuyến, tải và Offline | Đã phát “Lovers Rock” trong trình phát Sora Android qua nguồn Sora PC, tải và thấy bài trong Đã tải khi app đang mở. Android phát lại được khi cả Wi-Fi lẫn dữ liệu đều tắt. iPhone Simulator đã tải và phát offline danh mục mẫu sau khi mở lại. Các kết quả YouTube chưa tải cần máy chủ Sora đang kết nối. |
| Thư viện | Đã kiểm tra Hub ở 329 dp, kết nối PC, sửa playlist cục bộ, thích và bỏ thích với quyền PC, tải theo nhóm, nhập MP3/WAV và phát lại từ Nghe gần đây. Google OAuth và phản hồi YouTube Music đã được kiểm thử bằng dữ liệu mô phỏng. Chỉnh playlist của YouTube Music và kiểm thử tài khoản thật còn mở. |
| Hàng đợi, lời và hẹn giờ | Đã kiểm tra lưu và đổi thứ tự hàng đợi, gợi ý từ PC, tự cuộn lời và tua bằng dòng lời. Hẹn giờ theo phút và hết bài đã qua kiểm thử Android, gồm hẹn một phút khi app ở nền. Dịch và chỉnh lời còn thiếu. |
| Settings và hiệu ứng | Settings có 22 preset. Đã kiểm tra đổi theme, âm lượng, tốc độ và Offline. Ảnh nền cá nhân, EQ, crossfade, reverb, visualizer và tải trước theo Deck 2 còn thiếu. |
| Thống kê và tích hợp hệ điều hành | Mini Wrapped lưu lịch sử theo thiết bị và đã qua kiểm thử Android. Khay Windows, Discord RPC và cơ chế tự cập nhật bản PC hiện là chức năng của bản Windows. |
| Thiết bị và hiệu năng | Một lượt cuộn danh sách trên Android 15 trong Orca ghi nhận trung vị 16,7 ms và khoảng dài nhất 48 ms giữa 59 cặp khung hình. Gói iPhone ARM64 cần ký Apple để cài trên máy thật. Chưa đo hiệu năng trên điện thoại thật hoặc xác nhận phát nguồn YouTube trên iPhone thật. |

### Hiển thị sớm kết quả YouTube đã xác nhận là nhạc (`2026-12-12 14:02 (+07:00)`)

- Search hiển thị các kết quả đã xác nhận theo thứ tự YouTube và nối thêm phần còn lại vào cùng danh sách. Hai lượt đo “Adele Hello” trên cùng giả lập Orca cho kết quả đầu tiên lần lượt sau 7,9 giây trên bản trước và 4,7 giây trên bản mới.
- Trên APK mới đã xác nhận truy vấn video hướng dẫn lập trình trả danh sách trống và MV Adele phát âm thanh 48 kHz trong trình phát nhúng. Đã kiểm tra chữ ký APK, căn chỉnh và 12 kiểm thử lõi Rust.

### Trình phát YouTube trong Sora trên iPhone

- Trình phát trên iPhone mở video đã chọn bằng iframe YouTube trong WKWebView, có nút Quay lại để trở về đúng kết quả tìm kiếm. Đã kiểm tra mã điều khiển cho ARM64 và xác nhận gói iPhone chứa trình phát mới. XCTest trên iPhone 16 Simulator đã qua các bước mở Thư viện, quay lại Home, đổi cài đặt, tải bài và mở lại app để phát Offline. [Kết quả iOS](https://github.com/nguyenhoanthien555-collab/spotube-vibe/actions/runs/48944289478)

### Thư viện Sora PC trên Android và iOS (`2026-12-12 13:52 (+07:00)`)

- Hub Thư viện mở Playlists, Liked Songs, Albums và Artists từ máy chủ Sora PC đã kết nối. Có lối tắt đến Đã tải và Hàng đợi. Khi kết nối trong Settings rồi quay lại, app tự tải mục thư viện đang mở.
- Trong Orca, đã mở playlist cục bộ của PC, mở album và nghệ sĩ, cuộn Liked Songs với 300 bài, phát **Sneaky Snitch**, thêm bài vào hàng đợi và xác nhận bài xuất hiện ngay trong Đã tải. APK ARM64/x86-64 đã qua kiểm tra chữ ký và căn chỉnh. Kiểm tra biên dịch app, 12 kiểm thử lõi Rust và 3 kiểm thử luồng âm thanh đều đạt.
- Thư viện hiện đọc dữ liệu từ PC. Tạo/sửa playlist, nhập tệp nhạc cục bộ và kiểm thử thư viện trên iPhone thật còn mở.

### Giới hạn Search YouTube ở nội dung nhạc (`2026-12-12 13:40 (+07:00)`)

- Tab YouTube xác minh danh mục Music của từng video, kể cả khi dán liên kết. Đã kiểm tra trong Orca `Adele Hello` trả MV, live và karaoke, còn `rust programming tutorial` và liên kết video Education đều bị loại. Tab YouTube Music giữ kết quả bài hát.
- Android mở trình phát YouTube nhúng ngay trong Sora. Đã xác nhận `Hello` của Adele phát với luồng âm thanh 48 kHz trong Orca. iOS dùng cửa sổ Safari mở trong app và đã qua kiểm tra biên dịch phần gọi API. Phát YouTube nhúng chưa đưa vào thư viện Offline.

### Search trực tiếp trên YouTube Music và YouTube (`2026-12-12 13:03 (+07:00)`)

- Android trong Orca đã tìm “Adele Hello” trên YouTube Music và “rust programming tutorial” trên YouTube khi không còn đường nối PC. Đã cuộn danh sách, kiểm tra ảnh bìa và mở được video bằng YouTube. Tìm Trong Sora gồm danh mục đã kết nối và bài tải, còn Offline chỉ tìm bài đã lưu.
- Với máy chủ Sora đã kết nối, kết quả hỗ trợ phát và tải trong Sora theo nguồn của PC. Đã xác minh API trả đủ tệp M4A khi yêu cầu định dạng cho iOS và trả HTTP 502 khi nguồn không có dữ liệu. Ba bài kiểm thử backend và 12 bài kiểm thử lõi Rust đạt. Vẫn đang kiểm tra phát YouTube trong app khi không có PC, thư viện đồng bộ và độ mượt trên thiết bị thật.

### Kiểm tra Search với nguồn Sora PC (`2026-12-12 12:41 (+07:00)`)

- APK Android kết nối backend Sora chạy cục bộ trong môi trường thử cô lập. Đã xác nhận truy vấn “Adele Hello” trả kết quả từ `/api/search`. Bài **Monkeys Spinning Monkeys** của Kevin MacLeod phát từ `/api/stream`, hiện ngay trong **Đã tải** sau khi lưu và phát lại sau khi mở app với Wi-Fi, dữ liệu di động và chuyển tiếp cổng đều đã tắt.
- Đã tái hiện riêng lỗi backend trả HTTP 200 nhưng thiếu dữ liệu âm thanh. Đang kiểm tra phát ở lần tải đầu, hỗ trợ định dạng iOS và các màn thư viện PC.

### Kiểm tra lại thao tác Android trong Orca (`2026-12-12 12:31 (+07:00)`)

- Đã tái hiện trên APK 0.1.0 đã giao. Search tìm được “Bossa” trong danh mục có sẵn nhưng không tìm được “Adele”, trong khi nguồn YouTube Music của PC trả về “Hello”. Home cũ chỉ có một dãy cuộn ngang.
- Đã sửa cuộn dọc Home, giữ dãy Khám phá cuộn ngang, giữ truy vấn khi đổi màn hình và đóng bàn phím khi bấm Enter. Search và Đã tải dựng hàng theo vùng nhìn thấy. Thay đổi nút tải và ảnh bìa cập nhật trên danh sách hiện tại để hạn chế nhảy vị trí cuộn.
- Đã kiểm tra các thao tác trên APK mới trong Orca, gồm cuộn hai chiều ở Home, rời và quay lại Search, mở Đã tải và phát bản lưu. 12 kiểm thử lõi Rust đạt. Search nguồn PC, các mục thư viện và toàn bộ đối chiếu tính năng vẫn đang kiểm tra.

### Đóng gói APK Sora 0.1.0 (`2026-12-12 11:32 (+07:00)`)

- Đã build `Sora-Android-0.1.0.apk` từ `d6e4146`. Gói 23.843.534 byte gồm ARM64 và x86-64, yêu cầu Android 8.0 trở lên và dùng lại khóa ký phát triển của bản trước. Đã xác minh chữ ký v2/v3 và căn chỉnh ELF 16 KiB cho cả hai kiến trúc.
- Đã cài đè APK trên Android 15 x86-64 trong Orca, kiểm tra mã SHA-256 của app đã cài khớp với gói và phát lại **Bossa Antigua** trong thư viện tải xuống có sẵn. 12 kiểm thử Rust đạt.

### Kiểm thử Sora trên iPhone 16 Simulator (`2026-12-12 09:53 (+07:00)`)

- XCTest xác nhận phát trực tuyến **Bossa Antigua**, tải bài vào **Đã tải** ngay trong phiên đang mở và đổi theme **Liquid Glass**. Sau khi bật Offline và mở lại, Sora từ chối bài chưa tải và phát được bản đã lưu. Kiểm tra dữ liệu xác nhận tệp có đủ 9.069.455 byte và Sora lưu đúng theme, tốc độ 1,5× và chế độ Offline. [Kết quả và ảnh iOS](https://github.com/nguyenhoanthien555-collab/spotube-vibe/actions/runs/48921009178)
- Gói ARM64 dành cho iPhone đã build thành công và cần ký Apple trước khi cài lên máy thật. 12 kiểm thử lõi Rust đạt.

### Settings của Sora Mobile (`2026-12-11 21:43 (+07:00)`)

- Bánh răng mở Settings theo các nhóm của bản PC. Đã đưa 22 preset màu và nhóm chủ đề từ giao diện PC sang mobile. Ô nhập và các widget đổi phối màu theo preset sáng hoặc tối.
- Âm lượng, tốc độ, chế độ Offline và Auto-Radio hoạt động và lưu qua lần mở lại. Auto-Radio thêm bài trong danh mục đang mở, ưu tiên cùng nghệ sĩ. Settings cũng hiển thị dung lượng bài tải, phiên bản và thao tác dọn ảnh bìa trong bộ nhớ.
- Android trong Orca đã xác nhận mở Settings, đổi theme, kết nối nguồn, giữ tùy chọn sau khi mở lại, chặn bài trực tuyến khi bật Offline, phát tệp đã tải ở `1.5×` và thêm bài khi chuyển ở cuối hàng đợi. 12 kiểm thử Rust và Clippy đạt. Đã kiểm tra biên dịch riêng phần AVPlayer cho iOS ARM64.
- `2026-12-12 08:37 (+07:00)` đã xác nhận Sora khởi chạy trên iPhone 16 Simulator và kiểm tra hai gói iOS ARM64 có Settings mới. Gói iPhone thật cần chữ ký Apple và provisioning để cài. [Kết quả build iOS](https://github.com/nguyenhoanthien555-collab/spotube-vibe/actions/runs/48804695628)
- Các tính năng phụ thuộc YouTube Music, thư viện ảnh nền, DSP, tải trước, cập nhật trong app và tích hợp Windows vẫn cần triển khai trên mobile.

### Danh mục nhạc có sẵn trên Sora Mobile (`2026-12-11 20:57 (+07:00)`)

- Home hiển thị bốn bản thu đầy đủ của Kevin MacLeod theo giấy phép CC BY 4.0. Vẫn có thể kết nối nguồn HTTPS riêng và quay lại danh mục Sora trong Nguồn nhạc.
- Phát trực tuyến **Monkeys Spinning Monkeys** dài 2:05 trong Orca. Kéo dài thời gian tải cho mạng chậm và áp dụng giới hạn riêng cho mỗi lần đọc. Trong lượt kiểm tra lại, bài tự xuất hiện trong Đã tải khi lưu xong. Tắt Wi-Fi và dữ liệu di động rồi phát và tua đến 1:39.
- APK ARM64/x86-64 đã được ký và cài thử. Home của iPhone Simulator hiển thị danh mục khi mở và Xcode đã tạo gói iPhone ARM64 chưa ký. 10 kiểm thử lõi, kiểm thử danh mục và Clippy đạt.

### Đóng gói Sora Mobile (`2026-12-11 20:03 (+07:00)`)

- Thêm biểu tượng Sora trên màn hình chính của Android và iOS. APK Android 0.1.0 dùng mã Rust tối ưu, gồm `arm64-v8a` và `x86_64`, được ký bằng khóa phát triển. Đã xác minh chữ ký APK và căn chỉnh 16 KiB của thư viện native.
- Kiểm tra APK trong Android Emulator API 35 ở Orca. Đã phát qua HTTPS, tải bài từ Now Playing, thấy bài xuất hiện ngay trong Đã tải và phát lại khi tắt Wi-Fi và dữ liệu di động. Kiểm tra thêm phát, tua và lời đồng bộ sau khi đóng rồi mở app khi mất mạng. 10 kiểm thử Rust và Clippy đạt.
- Thiết lập workflow macOS để build Simulator và iPhone ARM64 độc lập. Đã sửa lỗi Bash 3 khi build Debug và lệnh kiểm tra kiến trúc bản iPhone. Sora mở được trên iPhone 16 Simulator và đã đối chiếu ảnh giao diện. Xcode đã tạo gói Release ARM64 cho iPhone thật. Gói này cần Apple Development Team và provisioning để ký.

### Tải bài và điều khiển phát từ Now Playing (`2026-12-11 14:51 (+07:00)`)

- Thêm **Tải bài**, **Trộn** và **Lặp** vào Now Playing. Trộn và Lặp dùng cùng trạng thái với Hàng đợi. Nút tải cập nhật khi đang tải hoặc đã lưu và chỉ xuất hiện khi bài có thể tải hoặc đã có bản lưu.
- Kiểm tra trên Android Emulator API 35 trong Orca. Cho máy chủ trả lỗi HTTP 503 ở lượt tải đầu, thử lại từ Now Playing và thấy bài xuất hiện trong Đã tải ngay khi hoàn tất. Tắt Wi-Fi và dữ liệu di động, mở lại bài từ Đã tải rồi tua để kiểm tra lời đồng bộ. Đã xác nhận trạng thái Trộn và Lặp hiển thị đúng trong Hàng đợi.
- 10 kiểm thử Rust và Clippy đạt. Đã build lại APK x86-64 và ARM64. Chưa kiểm tra trên iPhone.

### Thiết kế lại Sora Mobile (`2026-12-11 14:44 (+07:00)`)

- Dùng wordmark và biểu tượng từ Sora PC. Chuyển Home, Search, Đã tải và Hàng đợi xuống thanh điều hướng. Chạm tên bài ở thanh phát để mở Now Playing với bìa lớn, lời đồng bộ và thanh tua mới.
- Kiểm tra trên Android Emulator API 35 trong Orca. Search giữ kết quả trong vùng nhìn thấy khi bàn phím mở. Bài tải xong xuất hiện trong Đã tải ngay trong phiên. Tắt Wi-Fi và dữ liệu di động rồi kiểm tra phát, tua và đồng bộ lời từ tệp đã lưu.
- 10 kiểm thử Rust và Clippy đạt. Đã build APK x86-64 và ARM64. Giao diện dùng chung cho iOS, chưa chạy trên iPhone.

### Giao diện, hàng đợi và lời Sora Mobile (`2026-12-11 14:34 (+07:00)`)

- Đối chiếu giao diện PC trong Orca. Mobile dùng font Plus Jakarta Sans, dãy bìa ngang ở Home, các biểu tượng trình phát từ PC và tab **Synced / Plain** trong Now Playing.
- Thêm xếp bài kế tiếp, đổi thứ tự, bỏ bài, trộn và lặp. Hàng đợi lưu qua lần mở lại. Lời do danh mục cung cấp được lưu cùng bài tải và có thể chạm để tua khi offline.
- Android Emulator API 35 trong Orca đã xác nhận hàng đợi `Alpha → Gamma → Beta` cùng chế độ trộn/lặp được khôi phục sau khi mở lại. Đã tải bài khi app đang chạy, ngắt cả Wi‑Fi và dữ liệu di động, rồi chạm dòng lời thứ hai để phát từ mốc 15 giây.
- 10 kiểm thử lõi và Clippy đạt. Đã build APK x86-64 và ARM64. Mã trình phát iOS kiểm tra biên dịch riêng đạt. Orca hiện chỉ có host Windows nên chưa chạy app trên iPhone.

### Điều khiển phát trên Sora Mobile (`2026-12-11 02:31 (+07:00)`)

- Thêm thanh tua, nút **Trước** và chuyển sang bài kế trong hàng đợi khi trình phát kết thúc bài. Đã thử tua gần cuối, thấy tự chuyển bài và bấm **Trước** để quay lại trên Android Emulator API 35.
- Clippy và 9 kiểm thử lõi đạt. APK x86-64 và ARM64 đã build lại. Mã AVPlayer kiểm tra biên dịch riêng cho iOS ARM64 đạt. Kiểm tra toàn bộ app iOS trên Windows dừng vì thiếu Apple SDK và `xcrun`.

### Ứng dụng thử nghiệm Sora Mobile (`2026-12-11 02:26 (+07:00)`)

- Nối giao diện Rust/Slint với danh mục nhạc HTTPS, tìm kiếm, trình phát hệ thống và thư viện **Đã tải**. Nguồn nhạc hiện dùng danh mục JSON có URL phát và URL tải riêng.
- Android Emulator API 35 đã mở APK, phát bài mẫu qua mạng, cập nhật mục **Đã tải** ngay trong phiên hoạt động và phát tệp cục bộ sau khi tắt Wi‑Fi, dữ liệu di động và ngắt máy chủ thử. Nhật ký Android ghi đủ 128.000 mẫu cho bài WAV 16 giây khi phát cục bộ. Đã kiểm tra giao diện sau khi sửa khoảng an toàn quanh thanh hệ thống.
- Đã đóng gói APK thử nghiệm x86-64 và ARM64. APK ARM64 xác minh được chữ ký debug. Kiểm thử trên thiết bị ARM64 thật và đóng gói iOS còn cần môi trường tương ứng.
- Phần này chưa kết nối thư viện YouTube Music theo tài khoản và chưa đạt toàn bộ tính năng của Sora PC 1.7.0.

### Thư viện bài đã tải cho Sora Mobile (`2026-12-11 02:02 (+07:00)`)

- Lưu riêng dữ liệu đang tải. Khi tệp hoàn tất và có thông tin bài hát, thư viện Rust phát sự kiện ngay cho màn hình đang theo dõi. Bài đã tải được ưu tiên khi chọn nguồn phát, kể cả khi mất mạng.
- Chín kiểm thử đạt, trong đó có ba ca cho cập nhật thư viện ngay, thử lại sau mất kết nối và hai lượt tải cùng bài. Clippy và `cargo check` cho Android/iOS ARM64 đều đạt.
- Chưa nối sự kiện vào màn hình Slint hoặc trình phát trên điện thoại. Chưa có bản cài để nghiệm thu luồng tải và nghe.

### Nền tảng Rust cho Sora Mobile (`2026-12-11 01:56 (+07:00)`)

- Lấy Sora PC 1.7.0 làm chuẩn. Thêm crate `mobile/` cho quy tắc hàng đợi, trộn bài, lặp, kích hoạt Radio ở cuối danh sách và đồng bộ thời gian lời bài hát.
- Sáu kiểm thử đạt. Clippy đạt và `cargo check` đạt cho `aarch64-linux-android` và `aarch64-apple-ios`.
- Chưa tích hợp giao diện, trình phát hoặc nguồn online. Kiểm tra mục tiêu Rust chưa bao gồm đóng gói hoặc chạy trên điện thoại.

### Phát Hành Chính Thức **Sora `v1.7.0`** & Bộ Cài 1-Click `Sora_Setup.exe` (`v1.7.0` - `2026-12-10 03:58`):
- **Đồng bộ phiên bản & đổi tên bộ cài sang `Sora_Setup.exe` (`version.json`, `frontend/app.js`, `frontend/index.html`, `main.py`, `backend/updater.py`, `SoraLauncher.rc`, `SpotubeSetup.cs`, `scripts/build_release_exe.py`)**:
  - Nâng chính thức lên **`v1.7.0`** (cache-bust `?v=18`), biên dịch lại native **`Sora.exe` (`1.7.0.0`)** và đóng gói bộ cài mới **`Sora_Setup.exe` (`24.75 MB`, `Sora Setup 1.7.0.0`)** lên repo phát hành `Spotube_released` (thay thế `Spotube_Setup.exe`).
  - Cập nhật Self-Updater (`backend/updater.py`) ưu tiên tải `Sora_Setup.exe` (giữ fallback `Spotube_Setup.exe`); bộ cài `Sora_Setup.exe` tự dọn shortcut `Spotube.lnk` cũ khi nâng cấp và bảo toàn 100% thư mục `data/`.
- **Kết quả kiểm thử bộ cài phát hành `Sora_Setup.exe` (`2026-12-10 03:58`)**:
  - **GUI bộ cài thật trên `winsta0\default`**: Hiển thị `Cài đặt Sora v1.7.0`, logo Sakura Pulse, thư mục mặc định `%LocalAppData%\Sora`, nút `Cài đặt Sora`.
  - **Cài mới sạch (`--silent`)**: Thư mục `data/` rỗng 100%, đủ 3 file Rust `.pyd`, `runtime\python313.dll`, `Sora.exe`, `Uninstall.exe`, `version.json = 1.7.0`, không còn `Spotube.exe`.
  - **Runtime độc lập (`PATH=C:\Windows\System32;C:\Windows`, `PYTHONNOUSERSITE=1`)**: Import đầy đủ backend & dependencies, PASS cả Rust `.pyd` (`score=150.0`) lẫn Python fallback (`FAST_ANYTHING_DISABLE=1`, `score=150.0`).
  - **Nâng cấp & Gỡ cài đặt sạch**: Giữ nguyên 100% `data/state.json` & `data/ytmusic_session.json` khi nâng cấp; `Uninstall.exe --uninstall --silent` xóa sạch thư mục cài đặt.

### Hoàn Thiện Hành Vi Thoát Hẳn Khi Bấm X, Bỏ Thông Báo Khay Hệ Thống & Ghim 1 Icon Taskbar (`dev trên nền v1.6.4` - `2026-12-10 03:50`):
- **Bấm `X` luôn thoát hẳn, bỏ hoàn toàn thông báo Windows balloon (`main.py`, `backend/tray_service.py`, `backend/app_state.py`, `frontend/index.html`, `frontend/features.js`, `frontend/app.js`)**:
  - Gỡ bỏ `TrayService.show_balloon` / `NIF_INFO` và `_tray_notified` để không bao giờ bật hộp thông báo chạy ngầm của Windows.
  - Sửa `_on_window_closing()` luôn trả `True` (thoát hẳn tiến trình khi bấm `X`), chỉ thu gọn im lặng xuống khay hệ thống khi người dùng chủ động bấm nút trong app (`#btn-tray-hide` ở thanh trên, nút `—` trong Mini-Player, hoặc nút `Thu xuống khay` trong Settings).
- **Sửa lỗi Windows 11 tách 2 icon Taskbar khi chạy `Sora.exe` (`main.py`)**:
  - Thêm `_is_native_sora_host()` (kiểm tra `GetModuleFileNameW(NULL)` == `Sora.exe`): khi chạy bằng native `Sora.exe`, không ghi đè `AppUserModelID` tùy biến nữa để Windows nhóm trực tiếp theo đường dẫn `Sora.exe`, đảm bảo ghim từ bất kỳ đâu (Taskbar, Desktop, Start Menu, Explorer) luôn đè khít lên **1 icon duy nhất** (chỉ giữ fallback `SetCurrentProcessExplicitAppUserModelID` khi chạy dev qua `pythonw.exe`).

### Đổi Tên Toàn Diện Sang **Sora**, Native Host `Sora.exe` (Sửa Task Manager), Mini-Player Không Khung & Tinh Gọn UI (`dev trên nền v1.6.4 — chờ duyệt phát hành` - `2026-12-10 03:37`):
> *Tuân thủ `RELEASE_RULES.md`: chưa nâng `"version"` trong `version.json` / `appVersion`, chưa tạo tag phát hành và chưa đụng `E:\Spotube_released` cho tới khi anh nghiệm thu & duyệt.*

- **1. Đổi tên toàn diện sang `Sora` & bỏ chữ `VIBE` (`frontend/`, `main.py`, `backend/`, `SpotubeSetup.cs`, `scripts/build_release_exe.py`)**:
  - Đổi brand wordmark thành **`Sora`** (bỏ hẳn badge `VIBE`), tiêu đề cửa sổ, System Tray (`SoraTray`), Discord Rich Presence, Media Session, thư mục tải mặc định `~/Music/Sora` (giữ tương thích quét lại thư mục `~/Music/Spotube` cũ), icon `assets/sora.ico` / `assets/sora.png`, và shortcut Desktop/Start Menu `Sora.lnk`. Giữ nguyên địa chỉ repo GitHub trong `version.json` để Self-Updater tiếp tục hoạt động.
- **2. Sửa triệt để Task Manager hiện `Python` bằng Native Win32 Host `Sora.exe` (`SoraLauncher.c`, `SoraLauncher.rc`)**:
  - Biên dịch `Sora.exe` (C thuần Win32 nhúng trực tiếp `python313.dll` qua `LoadLibraryExW` + `Py_Main`, không dùng MinGW DLL ngoài, nhúng icon Sakura Pulse & `VERSIONINFO` `FileDescription="Sora"` / `ProductName="Sora"`).
  - Task Manager nay hiển thị trực tiếp tiến trình **`Sora` (`Sora.exe`)** và **0 tiến trình con `python.exe` / `pythonw.exe`**.
- **3. Tinh gọn giao diện Now Playing, Thanh Player & Loại bỏ 100% Emoji/Icon văn bản (`frontend/index.html`, `frontend/styles.css`, `frontend/app.js`, `frontend/features.js`, `frontend/dsp.js`)**:
  - Gỡ bỏ hoàn toàn tính năng **Focus Lyrics** (nút mở rộng, overlay, CSS/JS, phím tắt `F`).
  - Bỏ dấu chấm thông báo trên nút **`⋯`** ở góc trên bên phải màn hình Now Playing.
  - Gỡ **100% Unicode emoji & ký tự trang trí** trên toàn bộ văn bản giao diện (`🏆 🎤 🌙 ✨ 🌸 🎲 🖼️ 🔍 🌐 ❤️ 💔 📻 📑 🔗 🗑 ➕ ⏭ ⬇ ✎ ▶ ✓ ♪ ✕`), giữ duy nhất các icon điều khiển SVG đơn sắc chuẩn.
  - Tinh gọn góc phải thanh phát nhạc dưới còn đúng **6 nút**: **Hẹn giờ (Sleep Timer)**, **Queue**, **Download**, **Endless Mode**, **Lyrics**, và **Âm lượng**; **Audio Pro Studio (EQ / Crossfade / Reverb)** mở gọn trong **Settings**.
  - Cho phép bấm trực tiếp vào **Tên bài hát & Ca sĩ** (`#mini-meta-trigger`) ở góc dưới bên trái để quay lại màn hình **Now Playing** (giống bấm vào ảnh bìa), tách biệt với nút Thích.
- **4. Mini-Player không khung (Frameless `460×156`) & Tự xuống 2 dòng cho lời dài (`main.py`, `frontend/index.html`, `frontend/styles.css`, `frontend/features.js`)**:
  - Tắt hoàn toàn thanh tiêu đề Windows (`FormBorderStyle.None`, `ControlBox = False`), áp dụng bo góc Windows 11 (`DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`), cho phép kéo di chuyển cửa sổ mượt bằng `DesktopBridge.start_window_drag()` (Win32 `ReleaseCapture` + `WM_NCLBUTTONDOWN`/`HTCAPTION`), chỉ giữ 2 nút mảnh bên trong (`—` thu xuống Tray, `⤢` mở lại đầy đủ) và khôi phục trọn vẹn thanh tiêu đề tối khi thoát Mini-Player.
  - Áp dụng **Phương án A**: lời bài hát dài trong Mini-Player tự xuống dòng gọn tối đa **2 dòng** (`-webkit-line-clamp: 2; line-height: 1.34`), không bị cắt lửng mất câu.
- **Kết quả kiểm chứng thực tế (`2026-12-10 03:36`)**:
  - **Audit tự động & Backend/Parity**: `py_compile` 15 file Python PASS, **0 emoji / 0 dấu vết Spotube-VIBE-Focus-dot** trên toàn bộ `frontend/*`, `TestClient(backend.server.app)` (`version=1.6.4`) PASS cả chế độ Rust lẫn Python fallback (`FAST_ANYTHING_DISABLE=1`).
  - **Playwright E2E (`0` lỗi JS/Console)**: Xác nhận đúng 6 nút góc phải thanh player, bấm `#mini-title` & `#mini-artist` đều quay về `nowplaying`, popover Sleep Timer/Settings/Stats/Context Menu/Audio Studio sạch 0 emoji, và lời dài trong Mini-Player `460×156` xuống chuẩn 2 dòng (`height=33.5px`).
  - **Chạy thực tế `E:\Spotube\Sora.exe` trên `winsta0\default`**: Xác nhận cửa sổ `Sora` (`1340×840`) và `SoraTray` thuộc trực tiếp **`NAME=Sora.exe` (`DESC=Sora`, `PY_KIDS=0`)**, `Ctrl+M` chuyển mượt sang Mini-Player không khung **`460×156` (`has_caption=False`, `is_topmost=True`)**, và `Ctrl+M` khôi phục sạch về `1340×840` (`has_caption=True`, `is_topmost=False`).

### Bản Dev Nâng Cấp Toàn Diện Audio Pro, Focus/Bilingual Lyrics, Queue/Playlist, Desktop Tray/Mini-Player & Offline (`dev trên nền v1.6.4 — chờ duyệt phát hành` - `2026-12-10 02:58`):
> *Tuân thủ `RELEASE_RULES.md`: chưa nâng `"version"` trong `version.json` / `appVersion`, chưa tạo tag phát hành và chưa đụng `E:\Spotube_released` cho tới khi anh nghiệm thu & duyệt.*

- **1. Âm thanh & Audio DSP (`frontend/dsp.js`, `frontend/features.js`, `frontend/app.js`, `backend/app_state.py`)**:
  - **Crossfade mượt (`0s–12s`) + Auto-Normalize**: Tích hợp Web Audio API `SpotubeAudioDSP` nối trực tiếp 2 deck (`deck-a`, `deck-b`) qua 2 `GainNode` độc lập dùng đường cong equal-power (cosine/sine), kết hợp `DynamicsCompressorNode` (Auto-Normalize có công tắc bypass sạch không click) cân bằng âm lượng giữa MV to và Audio nhỏ.
  - **Equalizer 10-band + Preset + Slowed + Reverb**: 10 band chuẩn ISO (`32Hz..16kHz`) bằng `BiquadFilterNode` cùng 7 preset (`Flat`, `Bass Boost`, `Pop`, `Vocal`, `Acoustic`, `Lo-Fi`, `Custom`), thanh tốc độ phát (`0.75x–1.50x`), công tắc `Preserve Pitch`, hiệu ứng `ConvolverNode` Reverb stereo tạo bằng thuật toán thuần JS và nút bật nhanh **Slowed + Reverb (0.85x)** — lưu bền vững vào `data/state.json`.
  - **Audio Visualizer theo nhịp bass**: Dùng `AnalyserNode` tạo quầng sáng nền động (`--viz-bass`) và thanh sóng tần số mảnh theo màu theme trên Now Playing & Focus Lyrics (chọn 4 chế độ `Cả hai / Quầng sáng / Sóng / Tắt` trong Audio Studio & Settings).
- **2. Lyrics & Giao diện Now Playing nâng cao (`frontend/index.html`, `frontend/styles.css`, `frontend/features.js`, `backend/lyrics_service.py`, `backend/lyrics_translator.py`)**:
  - **Tinh gọn thanh đầu Now Playing**: Giữ duy nhất bộ chuyển **`Synced | Plain`** ở chính giữa cho thoáng mắt; gom toàn bộ nguồn lời (`LRCLib • 52`), chỉnh lệch nhịp (`− 0.0s +`), Song ngữ/Phiên âm, Tìm lại và Tìm lời thủ công vào một menu popover mảnh sau icon **`⋯`** ở góc trên bên phải cùng icon monochrome **`⤢`** mở Focus Lyrics.
  - **Fullscreen / Focus Lyrics (kiểu Apple Music)**: Phím tắt `F` hoặc icon **`⤢`** mở chế độ toàn màn hình nền bìa album mờ động, chữ lời lớn rõ, tích hợp thanh tua/điều khiển/visualizer và thoát bằng `Esc`/`F`.
  - **Dịch lời / Phiên âm song ngữ**: Nút `🌐 Song ngữ` (Tiếng Việt / Phiên âm Romaji-Pinyin-Hàn / English) hiện dòng phụ ngay dưới từng dòng Synced lyric, có bộ dịch đa tầng (`Google GTX` → `MyMemory` lọc ưu tiên `MateCat`/`MT!` chạy song song 12 worker) + bộ phiên âm Kana/Hangul thuần Python offline và lưu cache trực tiếp trong `data/lyrics_cache.json`.
- **3. Hàng đợi, Playlist, Nghe gần đây & Hẹn giờ (`frontend/app.js`, `frontend/features.js`, `backend/app_state.py`, `backend/ytm_service.py`, `backend/server.py`)**:
  - **Drag & Drop Queue + Xóa sạch + Context Menu toàn cục**: Kéo thả đổi thứ tự bài trong Queue Drawer (`⋮⋮`), nút `Xóa sạch` hàng đợi, và menu chuột phải trên mọi bài hát (Phát ngay, Phát kế tiếp, Thêm vào cuối hàng đợi, Tạo Radio, Thêm vào Playlist, Thích, Tải xuống, Copy/Mở link YouTube, Xóa khỏi hàng đợi/playlist).
  - **Tạo & Sửa Playlist (Local + đồng bộ YouTube Music) + Nghe gần đây (`recentTracks`)**: Tạo/sửa/xóa playlist cục bộ hoặc đồng bộ trực tiếp lên YouTube Music qua `ytmusicapi` (`create_playlist`, `add_playlist_items`, `remove_playlist_items`, `edit_playlist`, `delete_playlist`), kèm kệ **Nghe gần đây** trên đầu trang Home và mục riêng ở Sidebar.
  - **Hẹn giờ tắt nhạc (Sleep Timer)**: Chọn `15 / 30 / 45 / 60 phút`, số phút tùy chỉnh hoặc `Hết bài hiện tại`, tự giảm âm lượng fade-out êm ái 8 giây cuối trước khi dừng và khôi phục mức âm lượng gốc.
- **4. Tiện ích Desktop Windows, Offline & Mini Wrapped (`main.py`, `backend/tray_service.py`, `backend/discord_rpc.py`, `backend/stats_service.py`, `backend/audio_engine.py`)**:
  - **System Tray & Mini-Player nổi (Always-on-Top)**: Khay hệ thống Windows thuần Win32 `ctypes` (`backend/tray_service.py`, không cần thư viện ngoài) với menu chuột phải (`Mở Spotube`, `Phát/Tạm dừng`, `Bài tiếp/trước`, `Mini-Player`, `Thoát hẳn`), tùy chọn bấm `X` thu gọn xuống khay, và chế độ **Mini-Player nổi** (`Ctrl+M`, `430×168`, `WS_EX_TOPMOST`, hiện bìa + 1 dòng lyric hiện tại + điều khiển + thanh tiến trình).
  - **Offline thông minh & Tải cả Playlist kèm Tag/Cover (`mutagen`)**: Nút `⬇ Tải cả danh sách` có thanh tiến trình & nút dừng trong trang Downloads, ưu tiên tải `.m4a` và tự nhúng tên bài/ca sĩ/album/ảnh bìa bằng `mutagen` + endpoint `/api/local-cover`; lập chỉ mục `cache_index.json` cho phép duyệt và phát lại toàn bộ `data/music_cache` (`219` bài sẵn có trên máy) ngay cả khi ngắt mạng.
  - **Mini Wrapped (`Thống kê`)**: Nhật ký cục bộ siêu nhẹ tại `data/listening_stats.json` hiển thị thời gian nghe, lượt phát, chuỗi ngày, khung giờ yêu thích, biểu đồ cột theo ngày, Top bài hát & Top nghệ sĩ (7 ngày / 30 ngày / Tất cả).
  - **Discord Rich Presence (`backend/discord_rpc.py`)**: Giao tiếp trực tiếp Windows Named Pipe (`\\.\pipe\discord-ipc-0..9`) bằng `os`/`struct` thuần Python (0 `pip install`), hiển thị trạng thái Listening + thanh thời gian + bìa album + nút mở YouTube Music, kèm công tắc bật/tắt & trạng thái kết nối trong Settings.
- **Kết quả kiểm chứng thực tế (`2026-12-10 02:57`)**:
  - **Backend + Rust & Python fallback**: Toàn bộ `py_compile`, `TestClient(backend.server.app)` (`version=1.6.4`), Local Playlist CRUD, `/api/offline/tracks` (`219` bài cache), `/api/lyrics/translate` (Romaji/Hangul + Tiếng Việt + disk cache hit), `StatsService`, `DiscordRPC` IPC frame, `mutagen` nhúng & trích cover art đều PASS; `backend.lyrics_service` PASS cả chế độ **Rust `.pyd`** lẫn **Python fallback (`FAST_ANYTHING_DISABLE=1`)** (`score=132.0`).
  - **Frontend E2E (Playwright Chromium)**: `PAGE_ERRORS=[]`, `CONSOLE_ERRORS=[]` (0 lỗi console, 0 lỗi 404); đã kiểm tra thị giác toàn bộ màn hình: Now Playing, Audio Pro Studio 10-band EQ, Focus Lyrics, Queue D&D + Context Menu, Sleep Timer + Bilingual, Mini Wrapped, Downloads & Offline Cache, Settings 2 cột, Light Theme (`Sakura Mist`) modal.
  - **Desktop PyWebView thật trên `winsta0\default`**: Xác nhận cửa sổ `Spotube` (`1340×840`) & `SpotubeTray` khởi chạy sạch, `Ctrl+M` chuyển mượt sang Mini-Player nổi `430×168` với `WS_EX_TOPMOST=True`, `Ctrl+M` khôi phục `1340×840`, và phím `F` mở Focus Lyrics mượt mà (`LIVE_PYWEBVIEW_DESKTOP_VERIFIED=TRUE`).

### Sửa Tìm Lời Nhạc Tag Đầu (`Vietsub | ...`), Đồng Bộ Rust `.pyd` & Chuẩn Hóa Xưng Hô Chung (`v1.6.4` - `2026-12-06 11:38`):
- **Khắc phục triệt để cắt nhầm tiêu đề có tag ở đầu (`backend/lyrics_service.py`, `.fast/ports/`, `frontend/app.js`)**:
  - Sửa `clean_track_title` (`_clean_segment_noise`) và `cleanLyricsSearchQuery()` để bỏ qua các đoạn tag đầu thuần nhiễu (`Vietsub | ...`, `[Vietsub] | ...`), chọn đoạn chứa tên bài thực sự và tách dấu `–` / `—` / `-` rút cặp `(Tên bài, Ca sĩ)`.
  - Mở rộng `_GENERIC_UPLOADER` (qua `_fold` trong cả Python lẫn 2 port Rust `build_query_variants` & `score_candidate`, biên dịch lại `.pyd`) nhận diện kênh `vietsub`, `engsub`, `moi ngay`, `nhac`, `karaoke`, `cover`, `remix`, `nightcore`.
- **Chuẩn hóa ngôn ngữ bản dùng chung (`frontend/app.js`)**:
  - Đổi toàn bộ 6 chỗ xưng hô cá nhân `"anh"` sang `"bạn"` / trung tính.
- **Kiểm chứng thực tế**: `Vietsub | Shadow of the Sun – Max Elto | Lyrics Video` (`Vietsub Mỗi Ngày`) tự động trả **`LRCLib • 25` dòng synced** và ô Tìm lời điền chuẩn `Shadow of the Sun Max Elto` (12 kết quả).

### Bản Cập Nhật Cầu Nối Sang Repo Phát Hành `Spotube_released` (`v1.6.3` - `2026-12-06 11:18`):
- **Chuyển kênh Self-Updater chính thức sang `nguyenhoanthien555-collab/Spotube_released` (`backend/updater.py`, `main.py`, `version.json`)**:
  - Thêm `?t=<timestamp>` + `Cache-Control: no-cache` khi tải `Spotube_Setup.exe` từ `raw.githubusercontent.com` để tránh cache CDN, và tự dọn `data/update_download/` sau khi nâng cấp (`cleanup_update_cache()`).
  - Đẩy đồng thời `v1.6.3` lên `spotube-vibe` (cầu nối cho máy dùng bản `<= 1.6.0` chuyển sang repo mới trước khi `spotube-vibe` khóa Private) và lên repo công khai `Spotube_released`.

### Đổi Icon Sakura Pulse, Bộ Cài 1-Click `Spotube_Setup.exe` & Updater Dự Phòng Đa Kênh (`v1.6.2` - `2026-12-06 02:39`):
- **Cơ chế Updater 2 tầng (`backend/updater.py`)**: Kiểm tra `Spotube_released` trước (cài nâng cấp trực tiếp qua `Spotube_Setup.exe --silent`), tự động dự phòng sang `spotube-vibe` (khi repo giữ Public hoặc chưa tạo `Spotube_released`) để không bao giờ bị lỗi 404.
- Đồng bộ lại bộ cài `E:\Spotube_released\Spotube_Setup.exe` (`v1.6.2`).

### Đổi Icon Sakura Pulse, Bộ Cài 1-Click `Spotube_Setup.exe` & Tách Repo `Spotube_released` (`v1.6.1` - `2026-12-06 02:30`):
- **Thiết kế & đóng gói Icon `Sakura Pulse` mới (`assets/spotube_vibe.ico`, `assets/spotube.ico`, `assets/spotube.png`, `Spotube.exe`)**:
  - Tách nền squircle bo cong siêu mịn không viền đen ở cả nền sáng & tối, xuất đủ 7 kích cỡ `16px..256px` trong `.ico` và biên dịch lại `Spotube.exe`.
- **Bộ cài Windows 1-Click `Spotube_Setup.exe` (`SpotubeSetup.cs`, `scripts/build_release_exe.py`)**:
  - Nhúng payload sạch (`runtime/`, `.fast/lib/*.pyd`, `backend/`, `frontend/`, `assets/`, `Spotube.exe`, `version.json`, `data/` rỗng) vào file `.exe` duy nhất (~24 MB) dùng trình biên dịch .NET gốc Windows (`csc.exe`).
  - Cài đặt vào `%LocalAppData%\Spotube` không cần quyền Admin, tự tạo Shortcut Desktop & Start Menu chuẩn icon, đăng ký Uninstall trong Windows Settings (`--uninstall`), hỗ trợ nâng cấp ngầm (`--silent --wait-pid=<PID> --dir="..." --relaunch`) bảo toàn 100% thư mục `data/`.
- **Đồng bộ Self-Updater sang `nguyenhoanthien555-collab/Spotube_released` (`backend/updater.py`, `backend/server.py`, `frontend/app.js`, `version.json`, `AGENTS.md`)**:
  - Tách repo source (`spotube-vibe`, Private) khỏi repo phát hành công khai (`Spotube_released` chỉ chứa `Spotube_Setup.exe`, `version.json`, `README.md`).

### Multi-Theme UI Studio (22 Core Themes + 805+ Anime/Japanese Adaptive Themes) (`v1.6.0` - `2026-12-06 01:48`):
- **Mở rộng 22 Core Themes chia 4 nhóm mềm mại dễ nhìn (`frontend/styles.css`, `frontend/app.js`)**:
  - Giữ nguyên mặc định **Obsidian Dark (`#0b0b0d`)**, bổ sung 15 theme mới cùng 7 theme nền tảng trong 4 nhóm `Glass & Aurora` (`Rosé Quartz`, `Iridescent Holo`), `Dark & Hi-Fi` (`Black & Gold`, `AMOLED Pitch`, `Emerald Lounge`, `Crimson Noir`, `Tokyo Night`, `Catppuccin Mocha`, `Nordic Fjord`, `Dracula Bloom`), `3D & Nghệ thuật` (`Dark Clay 3D`, `Swiss Editorial`), và `Sáng & Editorial` (`Sakura Mist`, `Matcha Zen`, `Cream Editorial`).
  - Thống nhất hệ tương phản `html[data-tone="light"]` cho toàn bộ theme sáng, làm mới Settings Theme Studio toàn chiều rộng (`grid-column: 1 / -1`, `max-width: 1160px`), tab lọc theo nhóm, nút `🎲 Ngẫu nhiên`, và popover chọn nhanh có cuộn gọn (`max-height: 440px`).
- **Category riêng `🌸 Anime / Japanese` với 805 tác phẩm osu! Fanart Contest + tự phối màu theo ảnh (`scripts/build_anime_manifest.py`, `assets/anime_themes.json`, `backend/server.py`, `backend/app_state.py`, `main.py`)**:
  - Lập chỉ mục **805 tác phẩm từ 46 thư mục cuộc thi** trên Google Drive, tính sẵn bảng màu thích ứng (`accent`, `accent2`, `bgTint`, `glow`) cho từng ảnh để **mỗi theme Anime đều thay đổi đồng bộ màu sắc toàn app**, thanh progress, viền kính dịu mắt, và lớp phủ scrim chữ rõ nét.
  - Bổ sung proxy cache ảnh nền `/api/themes/wallpaper/{file_id}` (`w400` / `w1600`, LRU 160 file trong `data/theme_wallpapers/`), endpoint chọn ảnh máy cá nhân `/api/themes/custom-wallpaper` + `DesktopBridge.pick_wallpaper_file` + trích xuất bảng màu HTML5 `<canvas>` (không cần `Pillow` ở runtime), thanh lọc thư mục/tìm kiếm và 2 slider chỉnh **Độ mờ nền (Blur)** / **Độ dịu (Dim)**.

### Sửa triệt để lỗi không bật app & ghim Taskbar biến thành Python (`v1.5.2` - `2026-12-06 01:18`):
- **Sửa lỗi import `HRESULT` trong `_bind_taskbar_app_properties` (`main.py`)**: Sửa `from ctypes.wintypes import HRESULT` (vốn luôn ném `ImportError` ngầm khiến Windows không nhận `PKEY_AppUserModel_RelaunchCommand` & `RelaunchIconResource` khi ghim Taskbar) thành `from ctypes import HRESULT`, kèm ghi log rõ thay vì nuốt lỗi im lặng.
- **Tách riêng cửa sổ app khỏi Windows Explorer (`_find_own_window` + `_bring_existing_to_front` trong `main.py`)**: Chặn trường hợp đang mở thư mục `E:\Spotube` trên Explorer (tiêu đề `"Spotube"`) khiến `FindWindowW` nhận nhầm Explorer là app đang chạy và thoát mà không mở app.
- **Kiểm chứng thực tế**: `SHGetPropertyStoreForWindow` + `SetValue` + `Commit` trả về `hr=0x0` đầy đủ cho `PKEY_AppUserModel_ID`, `RelaunchCommand=Spotube.exe`, `RelaunchIconResource=Spotube.exe,0` và `Spotube.exe` khởi chạy lên màn hình kèm icon xanh lá ngay cả khi Explorer `Spotube` đang mở.

### Tăng Tốc Tìm Kiếm & Hiển Thị Lyrics Toàn Diện + Port Rust `fast-anything` (`v1.5.1` - `2026-12-05 21:22`):
- **Đua song song đa nguồn & Chốt sớm (`backend/lyrics_service.py`)**:
  - Phá bỏ thác nước tuần tự bằng kiến trúc **Wave 1** (đua song song `LRCLib /api/get`, `LRCLib /api/search` top 3 variants, `YTMusic` trực tiếp theo `videoId`, và `NetEase` top 1) với cơ chế **Early Return** khi có bản Synced `score >= 88.0` khớp thời lượng (`<= 6s`) + hủy sớm tác vụ thừa (`cancel()`).
  - **Wave 2** chạy song song các fallback còn lại (`variants[3:]`, `NetEase` variant 2, YTM song search, và `YouTube CC`) với ngân sách timeout chặt (`4.0s` Wave 1 / `7.0s` Wave 2) và chống gọi lặp `_extract_yt_json3_subs`.
- **Tối ưu từng nguồn & tầng mạng**:
  - **NetEase (`_netease_search_list`)**: Chấm điểm lọc trước danh sách bài từ `/api/search/get` bằng `score_candidate` rồi fetch `/api/song/lyric` **song song** tối đa 2 ứng viên khớp nhất (thay vì fetch tuần tự 4 bài).
  - **YouTube CC (`_extract_yt_json3_subs` + `_youtube_timed_subtitles`)**: Dùng `_subs_ydl_pool` (tái sử dụng instance `YoutubeDL` thay vì khởi tạo mới mỗi lần) và chạy song song trích sub trực tiếp với tìm MV trên YouTube.
  - **HTTP Keep-Alive & Thread-safe YTMusic**: Mỗi worker thread dùng `requests.Session` riêng với `HTTPAdapter(pool_connections=16, pool_maxsize=32)`, client `YTMusic` riêng timeout `(1.8s, 2.5s)` (tránh treo `9.0s` trên session dùng chung) và `_FAST_TIMEOUT = (2.0, 4.0)`.
- **Cache đĩa bền vững + Singleflight + Prefetch hàng đợi (`backend/server.py`, `frontend/app.js`, `main.py`, `version.json`)**:
  - Thêm `data/lyrics_cache.json` (TTL 14 ngày cho Synced, 2 ngày cho Plain, 6 giờ cho `none`, giới hạn 1000 mục, `clear_override` / nút `↻ Tìm lại` xóa sạch cả RAM lẫn đĩa) và cơ chế **Singleflight** gộp request trùng lặp.
  - Bổ sung `POST /api/lyrics/prefetch` gọi từ `DualDeckEngine.triggerUpcomingPrefetch()` để tìm sẵn lời cho 2 bài kế tiếp trong hàng đợi.
  - Bổ sung `_resolve_site_packages()` trong `main.py` hỗ trợ tự tìm `.venv`/`runtime` của repo gốc khi khởi chạy trong git/Orca worktree; đồng bộ `v1.5.1` và cache-bust `?v=11` / `?v=10`.
- **Tăng tốc Rust (PyO3) qua `EL4CTEO/fast-anything`**:
  - Port mới và bật `backend.lyrics_service.build_query_variants` (gồm `_fold`, `clean_track_title`, `primary_artist`, `is_generic_uploader`): **`3.4×` nhanh hơn** (`34.3µs` → `10.1µs`, đạt `397/397` test tương đương).
  - Duy trì và build đầy đủ 2 port sẵn có: `score_candidate` (**`6.8×`**, `17.0µs` → `2.5µs`) và `parse_lrc` (**`2.8×`**, `19.3µs` → `7.0µs`).
- **Kết quả kiểm chứng thực tế (`2026-12-05 21:22`)**:
  - `TestClient(backend.server.app)` (`version=1.5.1`, `/`, `/api/lyrics`, `/api/lyrics/prefetch`) & cả hai chế độ **Rust** / **Python fallback (`FAST_ANYTHING_DISABLE=1`)** đều PASS.
  - Benchmark 10 bài thực tế (cold): trung bình **`0.99s`**, các bài phổ biến (`Chúng Ta Của Hiện Tại`, `Nơi Này Có Anh`, `Waiting For You`, `04 Chiec Khan Gio Am`) **`0.24s–0.36s`**, `SUPERCAR` giảm từ `9.46s` → **`3.10s`**, warm cache toàn bộ 10 bài **`0.042ms`** (`0.005ms` từ disk reload).
  - Kiểm chứng UI thật trên Chrome (`Playwright` + `uvicorn backend.server:app`) và desktop `Spotube.exe`: Track 1 cold render `0.84s` (`LRCLib • 99`), tự động bắn `POST /api/lyrics/prefetch`, chuyển sang Track 2 (`Nơi Này Có Anh`) hiển thị ngay `LRCLib • 57` trong **`4.7ms`**.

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
