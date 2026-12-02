#!/usr/bin/env bash
set -u
cd "$(dirname "$0")/.."
REL=./src-tauri/target/release/rimelauncher
DBG=./src-tauri/target/debug/rimelauncher
export GDK_BACKEND="${GDK_BACKEND:-x11,wayland}"

if [ "${RIME_GPU:-0}" != "1" ]; then
  export LIBGL_ALWAYS_SOFTWARE=1
  export WEBKIT_DISABLE_DMABUF_RENDERER=1
fi

if [ -x "$REL" ]; then
  exec "$REL"
fi

if [ ! -x "$DBG" ]; then
  echo "Missing binary. Build first: cargo build --release --manifest-path src-tauri/Cargo.toml" >&2
  exit 1
fi

VITE_PID=""
check_vite() {
  curl -fsS --max-time 2 http://127.0.0.1:5173/ 2>/dev/null | grep -q "<title>RimeLauncher</title>"
}

if ! check_vite; then
  if curl -fsS --max-time 1 -o /dev/null http://127.0.0.1:5173/ 2>/dev/null; then
    echo "Port 127.0.0.1:5173 is already in use by another process." >&2
    exit 1
  fi
  LOG_DIR="$HOME/.rimelauncher/logs"
  mkdir -p -m 700 "$LOG_DIR"
  npm run dev -- --host 127.0.0.1 > "$LOG_DIR/vite-dev.log" 2>&1 &
  VITE_PID=$!
  trap '[ -n "$VITE_PID" ] && kill "$VITE_PID" 2>/dev/null || true' EXIT INT TERM
  for _ in $(seq 1 40); do
    check_vite && break
    sleep 0.25
  done
  if ! check_vite; then
    echo "Vite failed to start. Check $LOG_DIR/vite-dev.log" >&2
    exit 1
  fi
fi

if [ -n "$VITE_PID" ]; then
  "$DBG"
else
  exec "$DBG"
fi
