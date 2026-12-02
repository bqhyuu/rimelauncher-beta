#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "$0")" && pwd)"
BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
ICON_DIR="${HOME}/.local/share/icons/hicolor/128x128/apps"

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"
install -m 755 "$DIR/rimelauncher" "$BIN_DIR/rimelauncher"
install -m 644 "$DIR/rimelauncher.png" "$ICON_DIR/rimelauncher.png"

sed "s|^Exec=.*|Exec=${BIN_DIR}/rimelauncher|" "$DIR/rimelauncher.desktop" > "$APP_DIR/rimelauncher.desktop"
chmod 644 "$APP_DIR/rimelauncher.desktop"

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
echo "Installed RimeLauncher to $BIN_DIR/rimelauncher"
