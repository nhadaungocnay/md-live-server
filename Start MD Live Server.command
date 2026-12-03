#!/usr/bin/env bash
cd "$(dirname "$0")"
RUST_BIN="./target/release/md-live-server"
if [ ! -x "$RUST_BIN" ]; then
  echo "⚙️  Chưa có binary Rust, đang build bằng cargo..."
  if command -v cargo >/dev/null 2>&1; then
    cargo build --release || exit 1
  else
    echo "❌ Không tìm thấy cargo. Vui lòng cài Rust (https://rustup.rs) hoặc tải bản build sẵn."
    read -p "Nhấn Enter để đóng..."
    exit 1
  fi
fi
exec "$RUST_BIN" --open
