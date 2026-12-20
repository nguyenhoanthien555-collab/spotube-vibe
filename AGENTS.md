# Spotube Vibe — Quy Tắc Phát Triển & Phát Hành Phiên Bản (Project Guidelines)

Tài liệu này áp dụng bắt buộc cho mọi phiên làm việc và agent khi chỉnh sửa hoặc phát hành phiên bản mới tại `E:\Spotube`.

> **QUY TẮC PHÁT HÀNH BẮT BUỘC (CẬP NHẬT 2026-12-20 — [RELEASE_RULES.md](file:///E:/Spotube/RELEASE_RULES.md))**:
> - **Sau MỌI lần cập nhật/sửa lỗi đã kiểm chứng xong**, **BẮT BUỘC** tự động tăng `"version"` trong `version.json` / `appVersion` / `?v=<N>`, build lại `Sora_Setup.exe` (hoặc APK ARM64 nếu sửa Mobile), đồng bộ sang `E:\Spotube\` và đẩy lên cả repo nguồn (`spotube-vibe`) lẫn repo release (`Spotube_released` / `E:\Spotube_released`) để app tự nhận Auto-Update ngay khi người dùng bấm **Kiểm tra** để test.
> - Chỉ dừng lại trước khi đẩy release nếu anh chủ động dặn *"chưa nâng version"* / *"chưa phát hành"*.

---

## 1. Bắt buộc tăng phiên bản & phát hành sau mỗi lần update (Release Checklist)

Sau mỗi đợt chỉnh sửa/sửa lỗi đã kiểm thử pass, để hệ thống Self-Updater (`backend/updater.py`) luôn nhận bản mới ngay khi anh kiểm tra (xem chi tiết tại [RELEASE_RULES.md](file:///E:/Spotube/RELEASE_RULES.md)), **BẮT BUỘC** thực hiện đủ 5 bước sau theo đúng thứ tự:

1. **Tăng số phiên bản SemVer trong [version.json](file:///E:/Spotube/version.json)**:
   - Updater đọc `releaseRepo` (`nguyenhoanthien555-collab/Spotube_released`) từ `https://raw.githubusercontent.com/nguyenhoanthien555-collab/Spotube_released/main/version.json` (vì repo dev `spotube-vibe` là Private).
   - Khi phát hành bản mới, cần build lại `Sora_Setup.exe` bằng `python scripts/build_release_exe.py` sang `E:\Spotube_released` và push cả `spotube-vibe` lẫn `Spotube_released`.
   - Nếu không tăng `"version"` (ví dụ `1.6.0` → `1.6.1`), app phía người dùng khác sẽ **không phát hiện có bản cập nhật**.
   - Viết `"changelog"` ngắn gọn, rõ ràng bằng tiếng Việt mô tả các điểm mới.
2. **Đồng bộ phiên bản & cache-bust ở Frontend / Launcher**:
   - Cập nhật `appVersion: "<X.Y.Z>"` mặc định trong `frontend/app.js`.
   - Tăng tham số `?v=<N>` cho `/static/styles.css?v=...` trong `frontend/index.html`, `/static/app.js?v=...` (nếu có), và `http://127.0.0.1:{port}/?v=...` trong `main.py` để WebView2 không giữ cache cũ.
3. **Cập nhật nhật ký [PROGRESS.md](file:///E:/Spotube/PROGRESS.md)**:
   - Ghi rõ thời gian hoàn thành (`YYYY-MM-DD HH:MM (+07:00)`), các thay đổi chính, và kết quả kiểm chứng thực tế.
4. **Kiểm chứng trước khi push**:
   - Chạy kiểm thử backend (`TestClient(backend.server.app)`), kiểm tra `backend.lyrics_service` (`score_candidate` / `parse_lrc`) vẫn chạy tốt cả chế độ Rust (`.fast/lib/*.pyd`) lẫn fallback Python (`FAST_ANYTHING_DISABLE=1`).
   - Chạy kiểm tra giao diện thật trên PyWebView (không ghi đè làm hỏng `data/state.json`), kiểm tra bằng ảnh chụp màn hình trước khi tuyên bố xong.
5. **Commit & Push sạch lên `origin/main`**:
   - Kiểm tra `git status --short`: **TUYỆT ĐỐI KHÔNG** commit thư mục `data/`, `.venv/`, `runtime/`, `.fast/lib/*.pyd`, `.fast/ports/*/target/`, hoặc file `.tmp`/`.log`.
   - Push lên `https://github.com/nguyenhoanthien555-collab/spotube-vibe.git`.
   - Nếu `git push` trên Windows dùng `schannel` hoặc `gh.exe` bị treo:
     ```bat
     git config --global http.sslBackend openssl
     git config --global http.version HTTP/1.1
     git -c credential.helper= -c credential.helper=manager push -v
     ```

---

## 2. Quy tắc bảo toàn Self-Updater (`backend/updater.py`)

Khi người dùng bấm **Cập nhật ngay**, `updater.py` tải `archive/refs/heads/main.zip` và chỉ ghi đè:
- **Files**: `main.py`, `version.json`, `README.txt`, `SpotubeLauncher.cs`, `PROGRESS.md`
- **Dirs**: `backend/`, `frontend/`, `assets/`

Do đó:
- **Không bao giờ** xóa hoặc phụ thuộc cứng vào file mới ở thư mục ngoài danh sách trên nếu không cập nhật `UPDATABLE_FILES` / `UPDATABLE_DIRS` trước từ phiên bản trước.
- **Không thêm thư viện Python ngoài mới** (`pip install ...`) mà `runtime/` trên máy bạn người dùng chưa có — nếu buộc phải thêm dependency mới thì phải báo rõ để đóng gói lại bản `Spotube_Portable.zip` mới.
- **Giữ nguyên 100% dữ liệu người dùng**: Không thay đổi cấu trúc phá tương thích ngược đối với `data/state.json`, `data/ytmusic_session.json`, `data/home_cache.json`, `data/lyrics_overrides.json`.
- **Rust (`fast-anything`) fallback**: Mọi hàm tăng tốc trong `.fast/ports/` đều phải giữ nguyên bản Python dự phòng trong `backend/` để cả máy chạy bản GitHub zip (chưa build `.pyd`) lẫn bản Portable đều hoạt động mượt.

---

## 3. Đóng gói bản Portable (`E:\Spotube_Portable.zip`)

Khi cần build lại bản nén gửi trực tiếp cho người dùng mới:
1. Giữ nguyên `Spotube/runtime/` (Python 3.13 độc lập + `site-packages`).
2. Bao gồm mã nguồn mới nhất (`assets/`, `backend/`, `frontend/`, `main.py`, `PROGRESS.md`, `Spotube.exe`, `SpotubeLauncher.cs`, `version.json`) + các file `.pyd` trong `.fast/lib/`.
3. Chỉ nhúng file dữ liệu sạch trong `data/` nếu chủ sở hữu yêu cầu chia sẻ sẵn tài khoản (`ytmusic_session.json`, `home_cache.json`, `state.json`, `lyrics_overrides.json`), **không** nhúng `data/music_cache/`, `data/webview_profile/`, hoặc file log.
4. Kiểm chứng khởi chạy cô lập (`PATH=C:\Windows\System32;C:\Windows`, `PYTHONNOUSERSITE=1`) xác nhận `PORTABLE_AUTH`, `PORTABLE_HOME_SECTIONS`, và Rust `.pyd` hoạt động trước khi hoàn tất file `.zip`.
