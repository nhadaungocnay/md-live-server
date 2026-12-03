# 🚀 MD Live Server (`v2.0.0 — Rust Engine`)

> **Ứng dụng xem Markdown cục bộ siêu nhẹ bằng Rust (`axum` + `pulldown-cmark` + `tokio`), tích hợp Native macOS App cửa sổ độc lập, Cây thư mục đa cấp có Cache, Vẽ sơ đồ Mermaid offline, Highlight-to-Note & Multi-Agent (ACP + OpenAI-Compatible API).**

[![Rust](https://img.shields.io/badge/rust-%3E%3D1.85-orange.svg)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![RAM](https://img.shields.io/badge/server%20RAM-~15%20MB-brightgreen.svg)]()

`md-live-server` đã được viết lại hoàn toàn bằng **Rust** (loại bỏ Node.js), đóng gói thành 1 file binary duy nhất (~3 MB), tiêu thụ chỉ **~15 MB RAM** cho server ngay cả khi mở workspace hơn **6.700 file `.md`**.

---

## 📸 Giao diện thực tế

### Màn hình chính (Chọn thư mục / Kéo thả / Mở gần đây)
![MD Live Server Welcome](docs/screenshots/welcome.png)

### Xem Markdown & Vẽ sơ đồ Mermaid offline
![MD Live Server Mermaid Preview](docs/screenshots/mermaid-preview.png)

---

## ✨ Tính năng nổi bật

- ⚡ **Siêu nhẹ với Rust**: Binary độc lập `~3 MB`, server chỉ tốn `~15 MB RAM`, `0% CPU` khi đứng yên, không cần cài Node.js.
- 🖥️ **Native macOS App cửa sổ riêng**: `MD Live Server.app` (Cocoa + WKWebView) mở trực tiếp trong cửa sổ độc lập (không thanh địa chỉ), hỗ trợ **tắt đồng bộ 2 chiều** (đóng app tự tắt server, bấm **🔌 Tắt Server** tự đóng app) và **kéo thả từ Finder**.
- 📂 **Chọn Thư mục / File trực tiếp trên giao diện (Không cần `.env`)**:
  - Hộp thoại Finder / Explorer / Zenity tích hợp sẵn (**Chọn thư mục** / **Chọn file** / **Nhập đường dẫn**).
  - Kéo & thả (Drag & Drop) file `.md` lẻ hoặc nguyên thư mục vào cửa sổ app.
  - Tự nhớ thư mục đang mở và lịch sử **Mở gần đây** trong `.md-server-config.json`.
- 🌲 **Cây thư mục đa cấp & Cache tức thì**:
  - Lưu cấu trúc cây thư mục vào `.md-tree-cache.json` để mở lại hàng nghìn file trong vài mili-giây, không kích hoạt quét ổ cứng lặp lại (`mdsync`).
  - Nút **`🔄 Sync`** chủ động đồng bộ lại cây thư mục khi có file mới.
  - Live Reload (`SSE`) chỉ theo dõi **đúng 1 file `.md` đang mở**.
- 📊 **Vẽ sơ đồ Mermaid offline**: Tự động render các khối ```` ```mermaid ```` (`flowchart`, `sequenceDiagram`, `erDiagram`...) bằng `assets/mermaid.min.js` tích hợp sẵn, kèm nút chuyển nhanh **Sơ đồ / Code**.
- 🤖 **Hybrid Multi-Agent (CLI) & Multi-Provider (API / Local LLM)**:
  - **Nhóm Agents (CLI)**: Antigravity (`agy`), Claude Code, Codex CLI, Gemini CLI, OpenCode CLI, và **thêm mới / xóa không giới hạn** các Agent CLI khác.
  - **Nhóm Providers (API / Local)**: Google Gemini API, OpenAI, OpenRouter, Ollama (Local), và **thêm mới / xóa** bất kỳ endpoint OpenAI-compatible nào.
  - **Tự tải danh sách Model (ACP)**: Giao tiếp chuẩn **Agent Client Protocol (`<cli> acp`)** giống OpenMausBot hoặc `GET /models` để tự động nạp danh sách model thật mà không cần hardcode.
  - Hỗ trợ **gửi kèm nội dung file đang mở**, **⏹ Dừng** stream giữa chừng, và tự lưu log vào `.notes/`.

---

## 📦 Cài đặt & Build từ mã nguồn

### Yêu cầu
- **Rust / Cargo** (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`)

### Build bản Release

```bash
git clone https://github.com/nhadaungocnay/md-live-server.git
cd md-live-server

cargo build --release
```

Binary sau khi build nằm tại: `target/release/md-live-server` (hoặc `target\release\md-live-server.exe` trên Windows).

---

## 🚀 Hướng dẫn sử dụng

### 1. Chạy như App Local
- **macOS**: Double-click **`MD Live Server.app`** (hoặc copy vào `/Applications/MD Live Server.app`) hoặc **`Start MD Live Server.command`**.
- **Windows**: Double-click **`Start MD Live Server.bat`**.

### 2. Chạy qua CLI

```bash
# Chạy server tại http://localhost:3456
./target/release/md-live-server

# Chạy và tự mở App / trình duyệt
./target/release/md-live-server --open

# Chỉ định thư mục tài liệu & cổng
./target/release/md-live-server -d ./docs -p 8080 --open

# Tắt tính năng AI Agent
./target/release/md-live-server --no-agent
```

---

## 📁 Cấu trúc thư mục

```text
md-live-server/
├── Cargo.toml                   # Cấu hình & dependencies Rust
├── Cargo.lock                   # Lockfile các crate
├── src/
│   ├── main.rs                  # Axum HTTP server, API routes & SSE
│   ├── config.rs                # Quản lý .md-server-config.json, .md-tree-cache.json, .env
│   ├── providers.rs             # Multi-Agent CLI (ACP) & OpenAI-compatible HTTP streaming
│   └── ui.rs                    # Giao diện HTML/CSS/JS, Cây thư mục, Mermaid & Modal
├── assets/
│   └── mermaid.min.js           # Bundle Mermaid chạy offline
├── icon.png                     # Icon ứng dụng & PWA
├── macos-app.m                  # Native macOS App wrapper (Cocoa + WKWebView)
├── MD Live Server.app/          # macOS App Bundle
├── Start MD Live Server.command # macOS Terminal launcher
├── Start MD Live Server.bat     # Windows launcher
├── .gitignore
├── LICENSE
└── README.md
```

---

## 📄 License

Dự án được phát hành dưới giấy phép [MIT](LICENSE).
Tác giả: **nhadaungocnay**
