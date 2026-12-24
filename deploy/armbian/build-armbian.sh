#!/usr/bin/env bash
set -euo pipefail

# Build JellyRust Server for Armbian STB (1GB RAM, transcoding DISABLED).
# Usage:
#   ./deploy/armbian/build-armbian.sh aarch64   # 64-bit Armbian (HG680P, B860H, S905X/W, RK3318, H616)
#   ./deploy/armbian/build-armbian.sh armv7     # 32-bit Armbian (armhf)
#   ./deploy/armbian/build-armbian.sh native    # Build directly on the Armbian STB

ARCH="${1:-aarch64}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"

cd "$ROOT_DIR"

case "$ARCH" in
  aarch64|arm64)
    TARGET="aarch64-unknown-linux-gnu"
    echo "==> Building for 64-bit Armbian STB ($TARGET) with transcoding OFF..."
    rustup target add "$TARGET" >/dev/null 2>&1 || true
    cargo build -p jellyrust-server --no-default-features --profile release-stb --target "$TARGET"
    BIN="target/$TARGET/release-stb/jellyrust-server"
    ;;
  armv7|armhf)
    TARGET="armv7-unknown-linux-gnueabihf"
    echo "==> Building for 32-bit Armbian STB ($TARGET) with transcoding OFF..."
    rustup target add "$TARGET" >/dev/null 2>&1 || true
    cargo build -p jellyrust-server --no-default-features --profile release-stb --target "$TARGET"
    BIN="target/$TARGET/release-stb/jellyrust-server"
    ;;
  native)
    echo "==> Building natively on host with transcoding OFF (low-RAM single-job mode)..."
    cargo build -p jellyrust-server --no-default-features --profile release-stb -j 1
    BIN="target/release-stb/jellyrust-server"
    ;;
  *)
    echo "Unknown arch: $ARCH (use: aarch64 | armv7 | native)" >&2
    exit 1
    ;;
esac

echo "==> Done! Stripped binary ready at: $BIN"
ls -lh "$BIN"
