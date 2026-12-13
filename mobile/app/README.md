# Sora Mobile

Ứng dụng Slint dùng thư viện Rust trong `mobile/` để chọn bài trong hàng đợi và quản lý tải xuống. Android dùng MediaPlayer, iOS dùng AVPlayer.

## Điều hướng

Thanh dưới có **Home**, **Search**, **Thư viện**, **Đã tải** và **Hàng đợi**. **Thư viện** mở Playlists, Liked Songs, Albums và Artists của Sora PC, cùng các mục trên thiết bị. Chạm tên bài ở thanh phát để mở **Now Playing**. Nút quay lại đưa về mục đang mở trước đó. Bánh răng ở góc trên mở **Settings**.

Trong **Thư viện → Nhạc trên máy**, bấm **Nhập tệp nhạc** để chọn một hoặc nhiều tệp bằng bộ chọn của Android hoặc iOS. Sora lưu một bản sao ngay trong phiên, đọc tên bài và nghệ sĩ khi có, rồi mở được bài khi offline. Tìm lại bài đã nhập qua mục **Trong Sora**. Nhập lại nội dung đã có giữ một bản trong thư viện.

**Thư viện → Nghe gần đây** lưu tối đa 50 bài đã phát trên thiết bị. Có thể phát từng bài, phát tất cả hoặc thêm vào Hàng đợi. **Xóa lịch sử** chỉ xóa danh sách này sau khi xác nhận. Các bài đã lưu vẫn phát được khi offline.

**Thư viện → Thống kê** hiển thị Mini Wrapped cho 7 ngày, 30 ngày hoặc toàn bộ lịch sử nghe trên thiết bị. Có thời gian nghe, lượt phát, chuỗi ngày, giờ nghe nhiều nhất, biểu đồ ngày, bài hát và nghệ sĩ đứng đầu. Mỗi lượt được tính từ 8 giây nghe. **Xóa thống kê** xóa lịch sử nghe dùng cho biểu đồ.

Trong **Now Playing**, bấm **Tải bài** để lưu bài đang phát nếu nguồn cấp URL tải. Bài sẽ hiện trong **Đã tải** ngay khi lưu xong. **Trộn** và **Lặp** điều khiển cùng một hàng đợi với màn hình **Hàng đợi**.

Nút đồng hồ trong **Now Playing** mở **Hẹn giờ tắt nhạc**. Có thể chọn 15, 30, 45, 60 phút, nhập 1–360 phút hoặc dừng khi hết bài hiện tại. Hẹn theo phút giảm dần âm lượng ở 8 giây cuối rồi tạm dừng. Dừng khi hết bài được ưu tiên trước Lặp và Auto-Radio.

Trong album, playlist hoặc mục bài hát đã thích, bấm **Tải tất cả** để xếp các bài có nguồn tải, chưa lưu trên máy, vào hàng đợi tải. Mỗi bài xuất hiện trong **Đã tải** ngay khi hoàn tất. Thư viện qua Wi-Fi mở được các bài có nguồn trực tuyến trong playlist lưu trên PC.

Trên Sora PC, chọn **Cho phép sửa playlist cục bộ từ điện thoại** trước khi bấm **Bật kết nối**. Dùng địa chỉ của lần kết nối đó trên điện thoại. **Thư viện → Playlists** có nút tạo, đổi tên, bỏ bài và xóa playlist cục bộ. Trong **Now Playing**, nút **+** thêm bài đang phát vào một playlist cục bộ của PC.

Để dùng nút trái tim cho bài từ Sora PC, bật **Cho phép thích hoặc bỏ thích bài hát từ điện thoại** trước khi tạo địa chỉ kết nối. Nút trái tim đọc và ghi trạng thái trên Sora PC. Nếu PC đang đăng nhập YouTube Music, Sora cũng gửi thay đổi tới tài khoản đó và hiển thị kết quả. Thư viện của tài khoản Google đăng nhập trên điện thoại hiện có quyền đọc.

## Settings

Mobile dùng bảng màu và 22 preset của Sora PC. **Audio Pro** có chỉnh âm lượng, tốc độ và Auto-Radio. Auto-Radio bổ sung bài chưa có trong hàng đợi từ danh mục đang mở, ưu tiên cùng nghệ sĩ. **Offline** chỉ phát bài đã tải và tự bỏ qua bài cần mạng khi chuyển bài. **Cache & Cập nhật** hiển thị dung lượng tải xuống, phiên bản và thao tác dọn ảnh bìa trong bộ nhớ. Theme, âm lượng, tốc độ, chế độ Offline và Auto-Radio được lưu qua lần mở lại.

Khi máy chủ Sora đã bật OAuth, **Settings → Tài khoản YouTube Music** cho phép đăng nhập Google để mở playlist và bài đã thích của tài khoản. Máy chủ sử dụng `SORA_GOOGLE_CLIENT_ID`, `SORA_GOOGLE_CLIENT_SECRET` và `SORA_GOOGLE_REDIRECT_URI`.

Ảnh nền Anime hoặc ảnh từ máy, EQ 10 dải, Crossfade, Reverb, Visualizer, tải trước, cập nhật in-app, khay hệ thống và Discord Rich Presence hiện có trên bản PC.

## Nguồn nhạc

Home có sẵn bốn bản thu đầy đủ của Kevin MacLeod. Các bài phát qua HTTPS và hỗ trợ tải xuống. Trong **Nguồn nhạc**, chọn **Dùng danh mục Sora** để quay lại danh mục có sẵn.

Để dùng nguồn riêng, nhập URL HTTPS của danh mục JSON trong **Nguồn nhạc**. Máy chủ cần cung cấp URL phát trực tiếp và có thể cấp riêng URL tải cho các bài cho phép lưu. Khi tải xong, bài xuất hiện trong **Đã tải** trong phiên đang mở. Sora ưu tiên tệp đã lưu mỗi khi mở bài đó.

**Search** tìm bài hát trên **YouTube Music** và video thuộc danh mục **Music** trên **YouTube**. Có thể nhập tên bài, tên nghệ sĩ hoặc dán liên kết video nhạc. Mục **Trong Sora** tìm các bài cục bộ và danh mục đã kết nối. Khi chạm một kết quả, Sora dùng nguồn đã kết nối để phát trong **Now Playing**. Nếu chưa có nguồn, nút **Kết nối nguồn** đưa tới ô nhập địa chỉ và Sora tự phát bài đã chọn sau khi kết nối.

Trong tab **YouTube Music**, chuyển giữa **Bài hát**, **Album**, **Nghệ sĩ** và **Playlist**. Ba bộ lọc bộ sưu tập dùng nguồn Sora PC và mở danh sách bài ngay trong app. Quay lại để giữ từ khóa và bộ lọc đang dùng.

Khi phát một bài tìm thấy trên YouTube Music hoặc YouTube qua Sora PC, app phát bài đã chọn trước rồi xếp thêm các bài gợi ý từ PC vào cuối **Hàng đợi**. Những bài đã xếp thủ công giữ nguyên vị trí.

Nếu PC và điện thoại cùng Wi-Fi, trên **Sora PC** mở **Settings → Phát trên điện thoại → Bật kết nối**. Sao chép địa chỉ vào **Settings → Máy chủ Sora PC** trên điện thoại. Giữ Sora PC mở trong khi nghe hoặc tải qua mạng. **Tắt kết nối** trên PC vô hiệu hóa địa chỉ cũ. Nếu đã có máy chủ Sora qua HTTPS, có thể dùng địa chỉ đó trong cùng ô. Sora dùng `/api/home`, `/api/search` và `/api/stream` để lấy danh mục, tìm kiếm, phát và lưu bài từ nguồn PC.

Nhạc trong danh mục Sora do Kevin MacLeod sáng tác và phát hành theo giấy phép CC BY 4.0. App phát và tải các tệp gốc của tác giả. [Monkeys Spinning Monkeys](https://incompetech.com/music/royalty-free/index.html?isrc=USUAN1400011) · [Bossa Antigua](https://incompetech.com/music/royalty-free/index.html?isrc=USUAN1700069) · [Carefree](https://www.incompetech.com/music/royalty-free/index.html?isrc=USUAN1400037) · [Casa Bossa Nova](https://incompetech.com/music/royalty-free/index.html?isrc=USUAN1600012) · [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)

```json
{
  "tracks": [
    {
      "id": "song-id",
      "title": "Tên bài",
      "artist": "Nghệ sĩ",
      "duration": 180,
      "format": "m4a",
      "stream_url": "https://music.example/song.m4a",
      "download_url": "https://music.example/song.m4a",
      "lyrics": { "synced": [{ "time": 2.5, "text": "Dòng lời đầu tiên" }] }
    }
  ]
}
```

`duration` tính bằng giây, `id` phải ổn định qua các lần tải danh mục. `format` là một trong `aac`, `flac`, `m4a`, `mp3`, `ogg`, `wav` hoặc `webm`. Dùng định dạng mà cả thiết bị đích hỗ trợ, chẳng hạn M4A/AAC hoặc MP3. Bỏ `download_url` cho bài chỉ phát trực tuyến. Bản debug cho phép nguồn HTTP tại `127.0.0.1` để kiểm thử qua `adb reverse`.

`lyrics` là tùy chọn. Dùng `synced` với thời điểm tính bằng giây hoặc `plain` cho lời không có mốc. Sora lưu lời cùng bài đã tải. Có thể chạm dòng lời để tua. Nút **+** xếp bài phát kế tiếp. Mục **Hàng đợi** cho phép đổi thứ tự, bỏ bài sắp phát, trộn và lặp. Thứ tự và chế độ phát được lưu qua lần mở app tiếp theo.

## Android

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-apk2 --locked
cargo apk2 build --manifest-path mobile/app/Cargo.toml --lib --target aarch64-linux-android
```

Dùng `x86_64-linux-android` cho máy giả lập x86-64. Android SDK Platform phải nằm trong dải API của NDK được chọn.

Để đóng gói APK ARM64 và x86-64 chung, chạy lệnh build với `--release` và bỏ `--target`. Đặt `CARGO_APK_RELEASE_KEYSTORE` và `CARGO_APK_RELEASE_KEYSTORE_PASSWORD` trong môi trường chạy lệnh để cargo-apk2 ký bằng khóa của dự án. APK nằm trong `target/release/apk` của app hoặc trong thư mục `CARGO_TARGET_DIR` nếu đã đặt biến này.

## iOS

Trên macOS có Xcode và XcodeGen, cài các Rust target `aarch64-apple-ios` và `aarch64-apple-ios-sim`. Chạy `xcodegen generate` trong `mobile/app/ios`, mở `SoraMobile.xcodeproj` và chọn đích chạy hoặc ký app trong Xcode.

Workflow [Sora iOS](https://github.com/nguyenhoanthien555-collab/spotube-vibe/actions/workflows/mobile-ios.yml) tạo bản `.app` cho Simulator ARM64, ảnh kiểm tra khởi chạy và bản `.app` ARM64 cho iPhone để ký bằng Apple Development Team. Để cài trên iPhone thật, chọn Team trong **Signing & Capabilities**, kết nối iPhone và chạy scheme `SoraMobile` từ Xcode.
