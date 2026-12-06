# Quy Tắc Phát Hành Từ Repo Code Nguồn Sang Repo Release (`RELEASE_RULES.md`)

Tài liệu này quy định **chốt chặn bắt buộc** giữa **repo code nguồn** và **repo phát hành**, áp dụng cho mọi phiên làm việc và mọi AI Agent thao tác trên dự án Spotube Vibe.

---

## 1. Phân định hai Repository

| Vai trò | Đường dẫn cục bộ | GitHub Repository | Nội dung được phép chứa |
| :--- | :--- | :--- | :--- |
| **Repo Code Nguồn (Dev)** | `E:\Spotube` | `nguyenhoanthien555-collab/spotube-vibe` | Toàn bộ mã nguồn (`backend/`, `frontend/`, `main.py`, `assets/`, `scripts/`, tài liệu). **Không** chứa `data/`, `.venv/`, `Spotube_Setup.exe`. |
| **Repo Phát Hành (Release)** | `E:\Spotube_released` | `nguyenhoanthien555-collab/Spotube_released` | **Chỉ** chứa sản phẩm build phát hành cho người dùng cuối: `Spotube_Setup.exe`, `version.json`, `README.md`. |

---

## 2. Nguyên Tắc Bất Biến (Strict Approval Gate)

> [!CAUTION]
> **KHÔNG CÓ SỰ ĐỒNG Ý CỦA ANH (CHỦ DỰ ÁN) → KHÔNG PHÁT HÀNH, KHÔNG NÂNG VERSION.**

1. **Khi anh CHƯA duyệt**:
   - **TUYỆT ĐỐI KHÔNG** đẩy (`git push`), commit bản build mới, hay đồng bộ tệp sang nhánh phát hành (`main` hoặc bất kỳ nhánh nào) của repo `Spotube_released` (`E:\Spotube_released`).
   - **TUYỆT ĐỐI KHÔNG** tăng số `"version"` trong [version.json](file:///E:/Spotube/version.json), không tăng `appVersion` trong [app.js](file:///E:/Spotube/frontend/app.js), và không tạo Git tag phiên bản mới (`vX.Y.Z`) — để tránh app trên máy người dùng khác tự động báo có bản cập nhật khi bản mới chưa được nghiệm thu.
   - Mọi chỉnh sửa tính năng, sửa lỗi, tối ưu UI chỉ được thực hiện và kiểm thử trong **repo code nguồn (`E:\Spotube`)**.

2. **Thẩm định trước khi xin anh duyệt**:
   - Trước khi báo cáo để anh duyệt phát hành, phải chạy đủ kiểm thử backend, chế độ Rust (`.fast/lib/*.pyd`) & Python fallback (`FAST_ANYTHING_DISABLE=1`), và tự mở xem ảnh chụp màn hình giao diện thật trên PyWebView.
   - Trình bày tóm tắt thay đổi + ảnh/bằng chứng kiểm chứng rõ ràng và **dừng chờ anh duyệt**.

---

## 3. Quy Trình Thực Hiện CHỈ KHI Anh Đã Duyệt Release

Chỉ sau khi anh xác nhận đồng ý rõ ràng (ví dụ: *"ok duyệt"*, *"lên version đi em"*, *"đẩy sang repo release"*), Agent mới được phép thực hiện lần lượt các bước sau:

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

## 4. Tóm tắt nhanh trạng thái được phép

- **Đang dev / chưa duyệt**: Chỉnh sửa & test tại `E:\Spotube` | Version **GIỮ NGUYÊN** | `E:\Spotube_released` **KHÔNG ĐỘNG TỚI**.
- **Anh đã duyệt**: **Nâng version** → **Build `Spotube_Setup.exe` & Test** → **Push source (`spotube-vibe`) & Push release (`Spotube_released`)**.
