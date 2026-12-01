<div align="center">

<img src="app/src-tauri/icons/sonder.svg" alt="Sonder" width="128" />

<h1>Sonder</h1>

**Trình phát nhạc lossless cục bộ, bit-perfect PCM & DSD, chuỗi DSP kiểu Roon và stream qua mạng LAN tới điện thoại.**

[![Latest Release](https://img.shields.io/github/v/release/Hong-Duc-Dev-Labs/sonder?style=for-the-badge&color=389BFF)](https://github.com/Hong-Duc-Dev-Labs/sonder/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Hong-Duc-Dev-Labs/sonder/total?style=for-the-badge&color=1B49C8)](https://github.com/Hong-Duc-Dev-Labs/sonder/releases)
![Platforms](https://img.shields.io/badge/Platforms-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-0B1A3A?style=for-the-badge)
![Bit-Perfect](https://img.shields.io/badge/Bit--Perfect-PCM%2032--bit%2F384kHz%20%C2%B7%20DSD256-111111?style=for-the-badge)

[Tiếng Việt](README.md) | [English](README.en.md)

</div>

---

Sonder gồm lõi âm thanh viết bằng Rust, vỏ Tauri 2 và giao diện Svelte 5 (Runes). Giao diện
Atmospheric Cosmic Glass dùng nền đen tuyệt đối (`#000000`), lớp sương mù GPU (`FogBackdrop`)
cùng đĩa than và cần đọc (`VinylDisc` + `Tonearm`) trên màn Now Playing. Khi tắt toàn bộ DSP
và âm lượng phần mềm, dữ liệu gửi tới DAC chính là các sample đã giải mã, và điều đó được kiểm
chứng chứ không chỉ là giả định.

## ✨ Tính năng nổi bật

**🎧 Bit-Perfect PCM & DSD**
- FLAC, ALAC (M4A), WAV, AIFF, DSF, DFF, tới **32-bit/384 kHz** và **DSD256**.
- Chế độ độc quyền qua WASAPI (Windows), CoreAudio hog mode (macOS), ALSA `hw:` (Linux), kèm chế độ Shared tùy chọn.
- DSD qua DoP, native DSD (khi driver hỗ trợ) hoặc PCM; **PCM → DSD64/128/256** bằng bộ điều chế sigma-delta bậc 5 hoặc 7.

**🎛️ Chuỗi DSP chuyên nghiệp**
- Headroom → **SRC** (bộ lọc của Sonder hoặc bảng Roon bạn sở hữu) → **Convolution** (WAV IR) → **PEQ 32 băng** → **bs2b Crossfeed** → **EBU R128 levelling** → Dither.
- **AutoEQ**: tìm trong khoảng 8.800 hiệu chỉnh tai nghe và áp dụng chỉ với một cú nhấp; nhập/xuất định dạng Equalizer APO.
- Màn Now Playing hiển thị đường tín hiệu theo từng tầng xử lý.

**🔬 Kiểm tra chất lượng Lossless**
- Phân tích tần số cắt, độ sâu bit thực, phát hiện hi-res giả và file chuyển mã từ lossy, kiểm tra FLAC MD5, phổ theo thời gian (spectrogram).
- Kiểm tra một file, một album, một playlist hoặc cả thư viện; không tải lên và không sửa file nào.

**📚 Thư viện & Trải nghiệm nghe nhạc**
- Gapless và crossfade equal-power, các chế độ Vinyl Turntable / Cover / Stage.
- Lời bài hát đồng bộ (LRC/TTML cục bộ + trực tuyến), playlist với nhập/xuất M3U/M3U8.
- Thống kê nghe nhạc, hẹn giờ tắt, mini player luôn nổi trên cùng, sửa thẻ (tag), stream từ Google Drive.

**📱 Ứng dụng di động đồng hành (`Sonder Mobile`)**
- Máy chủ LAN tích hợp có TLS (`crates/sonder-server`), ghép nối bằng mã QR và tự tìm qua mDNS (`_sonder._tcp.`).
- Ứng dụng Android: [Hong-Duc-Dev-Labs/sonder-mobile](https://github.com/Hong-Duc-Dev-Labs/sonder-mobile) ([Tải APK](https://github.com/Hong-Duc-Dev-Labs/sonder-mobile/releases)).

## ⚡ Demo nhanh (CLI & Companion)

Lõi Rust chạy được không cần giao diện qua `sonder-cli`:

```sh
cargo run -p sonder-cli -- devices                                   # liệt kê thiết bị + định dạng hỗ trợ
cargo run -p sonder-cli -- play ~/Music/album --pcm-to-dsd dsd128    # chuyển PCM → DSD128 khi phát
cargo run -p sonder-cli -- play ~/Music/album --verify-hash          # chứng minh bit-perfect trên DAC thật
cargo run --release -p sonder-cli -- check track.flac --json         # báo cáo chất lượng lossless dạng JSON
```

Ghép nối Desktop ↔ Mobile:

1. Trong Sonder Desktop, mở `Settings → Mobile Streaming` và bật stream thư viện (cổng `48210`).
2. Nhấn **Pair Android device** để hiện mã QR dùng một lần (hiệu lực 5 phút, chứa dấu vân tay TLS).
3. Trong Sonder Mobile, quét mã QR hoặc chọn máy chủ được tìm thấy qua mDNS.

## 📥 Tải xuống & Cài đặt

| Nền tảng | Gói cài đặt |
|---|---|
| 🪟 Windows | `.exe` / `.msi` |
| 🍎 macOS (Universal) | `.dmg` |
| 🐧 Linux | `.AppImage` / `.deb` |
| 🤖 Android (Companion) | [Sonder Mobile Releases](https://github.com/Hong-Duc-Dev-Labs/sonder-mobile/releases) |

Bộ cài desktop có trên [GitHub Releases](https://github.com/Hong-Duc-Dev-Labs/sonder/releases/latest).
Ứng dụng tự cập nhật qua trình cập nhật có chữ ký minisign (`Settings → Updates`) và chỉ cài
khi bạn bấm xác nhận.

## 🛠️ Biên dịch & Kiểm thử

Cần Rust 1.98 (`rust-toolchain.toml`), Node 22 + pnpm 12 và
[các điều kiện tiên quyết của Tauri 2](https://tauri.app/start/prerequisites/); Linux cần thêm
`libasound2-dev` và WebKitGTK.

```sh
cd app && pnpm install && pnpm tauri dev     # môi trường phát triển, hot reload
cd app && pnpm tauri build                   # bộ cài nằm trong target/release/bundle/

cargo test --workspace                                  # gồm bộ kiểm thử nghiệm thu sonder-verify
cargo clippy --workspace --all-targets -- -D warnings
bash scripts/check-forbidden-files.sh
```

Ghi chú kiểm chứng trên phần cứng thật nằm ở [`docs/verification.md`](docs/verification.md);
hệ thống thiết kế nằm ở [`DESIGN.md`](DESIGN.md).
