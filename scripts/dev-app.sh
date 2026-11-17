#!/usr/bin/env bash
# Launch the debug (dev) build wrapped in a real Codifa.app bundle.
#
# `tauri dev` (and plain `cargo run`) execute a bare Mach-O binary, so macOS has
# no bundle to read a display name from and the Dock/menu bar fall back to the
# raw process name (or a stale cache like "Tauri App"). This script assembles a
# minimal .app wrapper around target/debug/codifa (gitignored, regenerated on
# every run) and opens it, so dev runs show up as "Codifa" with the app icon.
#
# Usage:
#   npm run dev:app             # rebuild debug binary if sources changed, start vite if needed
#   npm run dev:app -- --no-rebuild   # skip cargo build
#
# Frontend edits hot-reload through vite. Rust edits: rerun the script.
set -eu
cd "$(dirname "$0")/.."

APP_DIR="src-tauri/target/dev-app/Codifa.app"
BIN="src-tauri/target/debug/codifa"
VERSION=$(node -p "require('./src-tauri/tauri.conf.json').version")
PB=/usr/libexec/PlistBuddy

if [ "${1:-}" != "--no-rebuild" ]; then
  cargo build --manifest-path src-tauri/Cargo.toml
fi

if [ ! -x "$BIN" ]; then
  echo "error: $BIN not found (run with rebuild)" >&2
  exit 1
fi

# Assemble the wrapper bundle. src-tauri/Info.plist stays the single source of
# truth for the NS*UsageDescription keys TCC needs (mic, screenshots, Apple
# Events); the rest of the identity is added on top.
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
cp src-tauri/Info.plist "$APP_DIR/Contents/Info.plist"
set_key() {
  $PB -c "Add :$1 $2 $3" "$APP_DIR/Contents/Info.plist" 2>/dev/null \
    || $PB -c "Set :$1 $3" "$APP_DIR/Contents/Info.plist"
}
set_key CFBundleName string Codifa
set_key CFBundleDisplayName string Codifa
set_key CFBundleExecutable string codifa
set_key CFBundleIdentifier string com.codifa.app.dev
set_key CFBundlePackageType string APPL
set_key CFBundleInfoDictionaryVersion string 6.0
set_key CFBundleShortVersionString string "$VERSION"
set_key CFBundleVersion string "$VERSION"
set_key CFBundleIconFile string icon
set_key NSHighResolutionCapable bool true
set_key LSMinimumSystemVersion string 13.4
ln -sfn "$(pwd)/$BIN" "$APP_DIR/Contents/MacOS/codifa"
cp src-tauri/icons/icon.icns "$APP_DIR/Contents/Resources/icon.icns"

# Replace the previous wrapper instance (the installed app and `tauri dev`
# instances are untouched thanks to the dedicated dev bundle identifier).
osascript -e 'tell application id "com.codifa.app.dev" to quit' >/dev/null 2>&1 || true
sleep 1

# devUrl points at vite on :5173; start it when nothing is listening.
if ! nc -z 127.0.0.1 5173 2>/dev/null; then
  echo "starting vite (npm run dev)..."
  (npm run dev >/tmp/codifa-vite.log 2>&1 &)
  for i in $(seq 1 30); do
    nc -z 127.0.0.1 5173 2>/dev/null && break
    sleep 1
  done
fi

open "$APP_DIR"
