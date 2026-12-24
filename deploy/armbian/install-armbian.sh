#!/usr/bin/env bash
set -euo pipefail

# One-shot installer to run on the Armbian STB (as root / sudo).
# Usage:
#   sudo ./install-armbian.sh /path/to/jellyrust-server

if [[ "${EUID:-$(id -u)}" -ne 0 ]]; then
  echo "Jalankan script ini dengan sudo: sudo $0 <path-to-jellyrust-server-binary>" >&2
  exit 1
fi

BIN_PATH="${1:-}"
if [[ -z "$BIN_PATH" || ! -f "$BIN_PATH" ]]; then
  echo "Binary tidak ditemukan. Usage: sudo $0 /path/to/jellyrust-server" >&2
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

echo "==> Membuat user sistem 'jellyrust'..."
if ! id -u jellyrust >/dev/null 2>&1; then
  useradd --system --no-create-home --shell /usr/sbin/nologin jellyrust
fi

echo "==> Menyiapkan direktori data, cache artwork, dan konfigurasi..."
install -d -o jellyrust -g jellyrust -m 0750 /var/lib/jellyrust
install -d -o jellyrust -g jellyrust -m 0750 /var/cache/jellyrust/artwork
install -d -o root -g jellyrust -m 0750 /etc/jellyrust

echo "==> Memasang binary jellyrust-server..."
install -m 0755 "$BIN_PATH" /usr/local/bin/jellyrust-server

if [[ ! -f /etc/jellyrust/jellyrust.env ]]; then
  cp "$SCRIPT_DIR/jellyrust.env.example" /etc/jellyrust/jellyrust.env
  SECRET="$(od -An -tx1 -N24 /dev/urandom | tr -d ' \n')"
  sed -i "s|change-me-to-a-long-random-secret|${SECRET}|g" /etc/jellyrust/jellyrust.env
  chown root:jellyrust /etc/jellyrust/jellyrust.env
  chmod 0640 /etc/jellyrust/jellyrust.env
  echo "==> Dibuat /etc/jellyrust/jellyrust.env dengan JWT secret acak."
fi

echo "==> Memasang systemd service (MemoryHigh=128M, MemoryMax=256M)..."
install -m 0644 "$SCRIPT_DIR/jellyrust.service" /etc/systemd/system/jellyrust.service
systemctl daemon-reload
systemctl enable --now jellyrust.service

sleep 1
systemctl status jellyrust.service --no-pager || true
echo ""
echo "==> Verifikasi health endpoint:"
curl -sS http://127.0.0.1:8096/health || true
echo ""
echo "Selesai! Tambahkan folder media (misal /mnt/hdd/Movies) via API atau player JellyRust."
echo "Tips STB: Jika media di USB HDD tidak terbaca, pastikan user 'jellyrust' punya akses baca (chmod o+rX)."
