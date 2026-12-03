# ✨ MD Live Server — Showcase

Tài liệu mẫu minh họa khả năng render **Markdown**, **bảng biểu**, **công việc (task list)** và **biểu đồ Mermaid offline** trực tiếp trong **MD Live Server**.

---

## 1. Kiến trúc hệ thống (Mermaid Flowchart)

```mermaid
flowchart TB
    subgraph APP["🖥️ Desktop App (Native / Browser)"]
        UI["Sidebar: Cây thư mục đa cấp + Cache Sync"]
        MD["Markdown & Mermaid SVG Renderer"]
        CHAT["Hybrid Chat: Agents (CLI) + Providers (API)"]
    end

    subgraph RUST["⚡ Rust Server (Axum + Tokio)"]
        CACHE[".md-tree-cache.json"]
        WATCH["Single-File Live Reload (SSE)"]
        ACP["ACP Model Discovery (<cli> acp)"]
    end

    UI --> CACHE
    MD --> WATCH
    CHAT --> ACP
```

---

## 2. Luồng tương tác AI Agent (Sequence Diagram)

```mermaid
sequenceDiagram
    actor User
    participant App as MD Live Server
    participant Agent as CLI Agent / API Provider
    User->>App: Bôi đen đoạn text & nhập yêu cầu
    App->>Agent: Stream prompt (+ ngữ cảnh file nếu bật)
    Agent-->>App: Phản hồi SSE theo thời gian thực
    App-->>User: Hiển thị & lưu log vào .notes/
```

---

## 3. So sánh hiệu năng (Rust vs Node.js)

| Tiêu chí | Bản Node.js | Bản Rust (`v2.0.0`) |
| :--- | :---: | :---: |
| **RAM Server** | ~121 MB | **~15 MB** |
| **Dung lượng binary** | Cần cài Node.js | **~3 MB** (độc lập) |
| **CPU khi đứng yên** | ~0.0% | **0.0%** |

---

## 4. Danh sách kiểm tra (Task List)

- [x] Chọn thư mục / file trực tiếp trên giao diện (không cần `.env`)
- [x] Kéo thả file `.md` hoặc nguyên thư mục vào cửa sổ app
- [x] Cache cây thư mục đa cấp + nút `🔄 Sync`
- [x] Vẽ sơ đồ Mermaid hoàn toàn offline
- [x] Tích hợp Hybrid Multi-Agent CLI (chuẩn ACP) & Providers API

> 💡 **Mẹo**: Bôi đen bất kỳ đoạn văn bản nào trên trang này để tạo ghi chú và gửi cho AI Agent!
