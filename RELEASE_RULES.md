# Quy Tắc Phát Hành Từ Repo Code Nguồn Sang Repo Release (`RELEASE_RULES.md`)

Tài liệu này quy định **chốt chặn bắt buộc** giữa **repo code nguồn** và **repo phát hành**, áp dụng cho mọi phiên làm việc và mọi AI Agent thao tác trên dự án Spotube Vibe.

---

## 1. Phân định hai Repository

| Vai trò | Đường dẫn cục bộ | GitHub Repository | Nội dung được phép chứa |
| :--- | :--- | :--- | :--- |
| **Repo Code Nguồn (Dev)** | `E:\Spotube` | `nguyenhoanthien555-collab/spotube-vibe` | Toàn bộ mã nguồn (`backend/`, `frontend/`, `main.py`, `assets/`, `scripts/`, tài liệu). **Không** chứa `data/`, `.venv/`, `Spotube_Setup.exe`. |
| **Repo Phát Hành (Release)** | `E:\Spotube_released` | `nguyenhoanthien555-collab/Spotube_released` | **Chỉ** chứa sản phẩm build phát hành cho người dùng cuối: `Spotube_Setup.exe`, `version.json`, `README.md`. |

---

## 2. Nguyên Tắc Phát Hành Tự Động (Cập nhật theo chỉ thị 2026-12-20)

> [!IMPORTANT]
> **MỖI LẦN SỬA/UPDATE ĐÃ KIỂM CHỨNG → LUÔN LUÔN TĂNG VERSION & ĐẨY RELEASE ĐỂ TEST AUTO-UPDATE.**

1. Sau khi hoàn tất chỉnh sửa và kiểm thử pass (unit test / syntax / Rust fallback / live check khi cần), Agent **BẮT BUỘC**:
   - Tăng số `"version"` trong [version.json](file:///E:/Spotube/version.json), đồng bộ `appVersion` trong [app.js](file:///E:/Spotube/frontend/app.js), tăng `?v=<N>` trong [index.html](file:///E:/Spotube/frontend/index.html) & [main.py](file:///E:/Spotube/main.py) (và `versionName`/`versionCode` nếu sửa Mobile).
   - Đồng bộ sang `E:\Spotube\`, build lại `Sora_Setup.exe` (hoặc APK ARM64 nếu sửa Mobile) sang `E:\Spotube_released`.
   - Commit + tag + push lên **cả** repo nguồn (`spotube-vibe`) **lẫn** repo release (`Spotube_released`).
2. Chỉ bỏ qua bước nâng version / đẩy release khi anh nói rõ *"chưa nâng version"* hoặc *"chỉ sửa cục bộ chưa phát hành"*.

---

## 3. Quy Trình Thực Hiện Sau Mỗi Lần Update

Thực hiện lần lượt các bước sau:

1. **Nâng Version & Đồng bộ Metadata (chỉ làm tại bước này)**:
   - Tăng số phiên bản SemVer trong [version.json](file:///E:/Spotube/version.json) (ví dụ `1.6.2` → `1.6.3` hoặc `1.7.0`) và cập nhật `"changelog"` tiếng Việt rõ ràng.
   - Đồng bộ `appVersion` trong [app.js](file:///E:/Spotube/frontend/app.js), tăng cache-bust `?v=<N>` trong [index.html](file:///E:/Spotube/frontend/index.html) & [main.py](file:///E:/Spotube/main.py).
   - Cập nhật nhật ký phiên bản vào [PROGRESS.md](file:///E:/Spotube/PROGRESS.md).

2. **Đóng gói & Kiểm thử Bản Build Phát Hành**:
   - Biên dịch [Spotube.exe](file:///E:/Spotube/Spotube.exe) nếu có thay đổi launcher/icon.
   - Chạy `E:\Spotube\.venv\Scripts\python.exe E:\Spotube\scripts\build_release_exe.py` để tạo `Spotube_Setup.exe`, `version.json`, `README.md` sạch sang `E:\Spotube_released` (`data/` rỗng 100%).
   - Chạy kiểm thử bộ cài (`Spotube_Setup.exe`): cài mới sạch (`data/` rỗng), chạy runtime độc lập (`PYTHONNOUSERSITE=1`), nâng cấp bảo toàn `data/`, gỡ cài đặt sạch, và kiểm tra ảnh chụp UI bộ cài.
   - *(Nếu cần bản zip portable)*: Build lại `E:\Spotube_Portable.zip` sạch (`data/` rỗng), **tuyệt đối không chạm/xóa `E:\Spotube\data\` cá nhân của anh**.

3. **Đẩy Lên Hai Repository Theo Thứ Tự**:
   - **Bước 3a (Repo Code Nguồn)**: Kiểm tra `git status --short` tại `E:\Spotube` (không dính `data/`, `.venv/`, `.log`, `.pyd`), commit kèm tên phiên bản (`vX.Y.Z: ...`), gắn tag `vX.Y.Z`, rồi push lên `spotube-vibe` (`origin/main` + tag).
   - **Bước 3b (Repo Release)**: Kiểm tra `E:\Spotube_released` chỉ gồm `Spotube_Setup.exe`, `version.json`, `README.md`, commit kèm tên phiên bản (`vX.Y.Z: ...`), rồi push lên nhánh `main` của `Spotube_released`.

---

## 4. Tóm tắt nhanh trạng thái mặc định

- **Mỗi lần sửa/update xong (mặc định)**: **Kiểm thử pass** → **Tăng version & `?v=`** → **Đồng bộ `E:\Spotube\`** → **Build `Sora_Setup.exe` (hoặc APK)** → **Push source (`spotube-vibe` + tag) & Push release (`Spotube_released`)**.
- **Khi anh dặn *"chưa nâng version"***: Chỉ sửa & test cục bộ, giữ nguyên version và `E:\Spotube_released`.
