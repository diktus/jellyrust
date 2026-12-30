#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PKG_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$PKG_DIR"

if ! command -v brew >/dev/null 2>&1; then
  echo "Homebrew belum terpasang. Install dulu dari https://brew.sh"
  exit 1
fi

if [ ! -f "/opt/homebrew/include/mpv/client.h" ] && [ ! -f "/usr/local/include/mpv/client.h" ]; then
  echo "==> Memasang mpv (libmpv) via Homebrew..."
  brew install mpv
fi

echo "==> Mengompilasi JellyRustMac (Release)..."
swift build -c release

BIN_DIR="$(swift build -c release --show-bin-path)"
BIN_PATH="$BIN_DIR/JellyRustMac"
BUNDLE_RES="$BIN_DIR/JellyRustMac_JellyRustMac.bundle"
APP_DIR="$PKG_DIR/build/JellyRust.app"

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources" "$APP_DIR/Contents/Frameworks"
cp "$BIN_PATH" "$APP_DIR/Contents/MacOS/JellyRustMac"
chmod +x "$APP_DIR/Contents/MacOS/JellyRustMac"

[ -d "$BUNDLE_RES" ] && cp -R "$BUNDLE_RES" "$APP_DIR/Contents/Resources/"
[ -f "Sources/JellyRustMac/Resources/AppIcon.icns" ] && cp "Sources/JellyRustMac/Resources/AppIcon.icns" "$APP_DIR/Contents/Resources/AppIcon.icns"
[ -f "Sources/JellyRustMac/Resources/AppIcon.png" ] && cp "Sources/JellyRustMac/Resources/AppIcon.png" "$APP_DIR/Contents/Resources/AppIcon.png"

cat > "$APP_DIR/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>JellyRustMac</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>dev.jellyrust.macos</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>JellyRust</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.3.11</string>
  <key>CFBundleVersion</key>
  <string>17</string>
  <key>LSMinimumSystemVersion</key>
  <string>15.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSLocalNetworkUsageDescription</key>
  <string>JellyRust memerlukan akses jaringan lokal (LAN) untuk terhubung dan memutar film dari server JellyRust Anda.</string>
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsArbitraryLoads</key>
    <true/>
  </dict>
</dict>
</plist>
PLIST

echo "==> Membundle libmpv & dependensi dylib ke JellyRust.app..."
python3 "$SCRIPT_DIR/bundle_mpv.py" "$APP_DIR"

SIGN_ID="-"
if command -v security >/dev/null 2>&1; then
  DETECTED_ID="$(security find-identity -v -p codesigning 2>/dev/null | grep -E 'Apple Development|Developer ID Application' | head -n 1 | sed -E 's/.*"([^"]+)".*/\1/' || true)"
  if [ -n "$DETECTED_ID" ]; then
    SIGN_ID="$DETECTED_ID"
    echo "==> Menandatangani dengan sertifikat stabil: $SIGN_ID"
  else
    echo "==> Menandatangani ad-hoc (-) [Tips: toggle OFF lalu ON di Local Network jika macOS 15 memblokir]"
  fi
fi

codesign --force --deep --sign "$SIGN_ID" "$APP_DIR"

echo ""
echo "Selesai! Aplikasi tersedia di:"
echo "  $APP_DIR"
echo "Untuk memasang ke /Applications (dan hapus salinan build agar tidak bentrok izin Local Network macOS 15):"
echo "  rm -rf /Applications/JellyRust.app && mv \"$APP_DIR\" /Applications/JellyRust.app && open /Applications/JellyRust.app"
