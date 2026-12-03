#!/usr/bin/env bash
APP_ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
if [ ! -f "$APP_ROOT/target/release/md-live-server" ]; then
  APP_ROOT="/Volumes/Data/App/MD Live Server"
fi

export PATH="/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:$HOME/.local/bin:$HOME/.opencode/bin:$HOME/.bun/bin:$HOME/.npm-global/bin:$HOME/.cargo/bin:$HOME/.volta/bin:$HOME/.fnm/current/bin:$PATH"

RUST_BIN="$APP_ROOT/target/release/md-live-server"
if [ ! -x "$RUST_BIN" ]; then
  osascript -e 'display alert "MD Live Server" message "Không tìm thấy binary target/release/md-live-server." as critical'
  exit 1
fi

PORT="3456"
if [ -f "$APP_ROOT/.env" ]; then
  ENV_PORT="$(grep -E '^PORT=' "$APP_ROOT/.env" | head -n 1 | cut -d '=' -f2 | tr -d '[:space:]"'\''')"
  [ -n "$ENV_PORT" ] && PORT="$ENV_PORT"
fi

if curl -fsS --max-time 1 "http://localhost:${PORT}/api/workspace" 2>/dev/null | grep -q '"md-live-server"'; then
  exit 0
fi

cd "$APP_ROOT"
nohup "$RUST_BIN" > "$APP_ROOT/.server.log" 2>&1 < /dev/null &
exit 0
