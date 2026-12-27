#!/usr/bin/env bash
# Linux 桌面集成：构建 release 二进制并安装 ~/.local/share/applications/runotion.desktop 与图标
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

echo "==> [1/3] 构建 runotion-app 与 runotion-syncd (release)"
cargo build --release -p runotion-app --bin runotion-app -p runotion-sync --bin runotion-syncd

TARGET_DIR="$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN_DIR="$HOME/.local/bin"
APP_DIR="$HOME/.local/share/applications"
ICON_PNG_DIR="$HOME/.local/share/icons/hicolor/1024x1024/apps"
ICON_SVG_DIR="$HOME/.local/share/icons/hicolor/scalable/apps"
mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_PNG_DIR" "$ICON_SVG_DIR"

echo "==> [2/3] 安装二进制到 $BIN_DIR"
# 先写临时文件再 rename 原子替换，避免覆盖正在运行的可执行文件时 ETXTBSY/截断损坏
install_atomic() {
  local src="$1" dst="$2"
  local tmp="$dst.tmp.$$"
  cp "$src" "$tmp"
  chmod 755 "$tmp"
  mv -f "$tmp" "$dst"
}
install_atomic "$TARGET_DIR/release/runotion-app" "$BIN_DIR/runotion"
install_atomic "$TARGET_DIR/release/runotion-syncd" "$BIN_DIR/runotion-syncd"

echo "==> [3/3] 写入应用图标与 .desktop 启动器"
if [[ -f "$ROOT/crates/runotion-app/assets/AppIcon-1024.png" ]]; then
  cp "$ROOT/crates/runotion-app/assets/AppIcon-1024.png" "$ICON_PNG_DIR/runotion.png"
fi
cat >"$ICON_SVG_DIR/runotion.svg" <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128">
  <rect width="128" height="128" rx="28" fill="#1F1F1F"/>
  <rect x="26" y="20" width="76" height="88" rx="14" fill="#F7F7F5"/>
  <text x="64" y="84" font-family="sans-serif" font-size="64" font-weight="700" fill="#1F1F1F" text-anchor="middle">R</text>
</svg>
SVG

EXEC_PATH="${BIN_DIR}/runotion"
EXEC_ESCAPED="${EXEC_PATH//\\/\\\\}"
EXEC_ESCAPED="${EXEC_ESCAPED//\"/\\\"}"
cat >"$APP_DIR/runotion.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Runotion
GenericName=Local-First AI Workspace
Comment=Local-first, AI-native, Notion-style workspace built in pure Rust
Exec="${EXEC_ESCAPED}"
Icon=runotion
Terminal=false
Categories=Office;Utility;
StartupWMClass=Runotion
DESKTOP

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APP_DIR" || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" >/dev/null 2>&1 || true

echo "PASS: Linux 桌面集成完成（可从应用启动器搜索 Runotion 或终端执行 runotion / runotion-syncd）"
