#!/usr/bin/env bash
set -euo pipefail

# ==============================================================================
# JellyRust STB Armbian Installer (1GB RAM · Direct Play Only · Transcoding OFF)
#
# Cara pakai di STB Armbian (pilih salah satu):
#   1) Langsung 1 baris (tanpa git clone):
#      curl -fsSL https://raw.githubusercontent.com/diktus/jellyrust/main/installer.sh | sudo bash
#
#   2) Dari hasil git clone (memakai binary di folder ./prebuilt/):
#      git clone https://github.com/diktus/jellyrust.git && cd jellyrust
#      sudo ./installer.sh
# ==============================================================================

GITHUB_REPO="${JELLYRUST_REPO:-diktus/jellyrust}"
GITHUB_BRANCH="${JELLYRUST_BRANCH:-main}"
INSTALL_BIN="/usr/local/bin/jellyrust-server"
ENV_FILE="/etc/jellyrust/jellyrust.env"
SERVICE_FILE="/etc/systemd/system/jellyrust.service"
DATA_DIR="/var/lib/jellyrust"
CACHE_DIR="/var/cache/jellyrust/artwork"

if [[ "${EUID:-$(id -u)}" -ne 0 ]]; then
  echo "[ERROR] Jalankan installer ini dengan sudo/root:" >&2
  echo "  sudo bash installer.sh" >&2
  exit 1
fi

RAW_ARCH="$(uname -m)"
case "$RAW_ARCH" in
  aarch64|arm64)
    ASSET_NAME="jellyrust-server-linux-aarch64"
    ARCH_LABEL="ARM64 (aarch64)"
    ;;
  armv7l|armv7|armhf)
    ASSET_NAME="jellyrust-server-linux-armv7"
    ARCH_LABEL="ARMv7 (32-bit armhf)"
    ;;
  x86_64|amd64)
    ASSET_NAME="jellyrust-server-linux-x86_64"
    ARCH_LABEL="x86_64"
    ;;
  *)
    echo "[ERROR] Arsitektur tidak didukung otomatis: $RAW_ARCH" >&2
    exit 1
    ;;
esac

echo "============================================================"
echo " JellyRust Server Installer — Armbian STB 1GB RAM Edition"
echo " Arsitektur terdeteksi : $ARCH_LABEL ($RAW_ARCH)"
echo " Mode                  : Direct Play Only (Transcoding OFF)"
echo "============================================================"

# 1. Tentukan sumber binary: lokal ./prebuilt/ atau unduh dari GitHub
SCRIPT_DIR=""
if [[ -n "${BASH_SOURCE[0]:-}" && -f "${BASH_SOURCE[0]}" ]]; then
  SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fi

TMP_BIN="$(mktemp /tmp/jellyrust-server.XXXXXX)"
cleanup() { rm -f "$TMP_BIN"; }
trap cleanup EXIT

if [[ -n "$SCRIPT_DIR" && -f "$SCRIPT_DIR/prebuilt/$ASSET_NAME" ]]; then
  echo "==> Menggunakan binary precompiled lokal: $SCRIPT_DIR/prebuilt/$ASSET_NAME"
  cp "$SCRIPT_DIR/prebuilt/$ASSET_NAME" "$TMP_BIN"
else
  RELEASE_URL="https://github.com/${GITHUB_REPO}/releases/latest/download/${ASSET_NAME}"
  RAW_URL="https://raw.githubusercontent.com/${GITHUB_REPO}/${GITHUB_BRANCH}/prebuilt/${ASSET_NAME}"

  echo "==> Mengunduh $ASSET_NAME dari GitHub Releases..."
  if command -v curl >/dev/null 2>&1; then
    if ! curl -fL --progress-bar "$RELEASE_URL" -o "$TMP_BIN"; then
      echo "==> Fallback: mengunduh dari branch repository ($RAW_URL)..."
      curl -fL --progress-bar "$RAW_URL" -o "$TMP_BIN"
    fi
  elif command -v wget >/dev/null 2>&1; then
    if ! wget -q --show-progress -O "$TMP_BIN" "$RELEASE_URL"; then
      echo "==> Fallback: mengunduh dari branch repository ($RAW_URL)..."
      wget -q --show-progress -O "$TMP_BIN" "$RAW_URL"
    fi
  else
    echo "[ERROR] curl atau wget tidak ditemukan. Pasang dulu dengan: sudo apt-get install -y curl" >&2
    exit 1
  fi
fi

chmod +x "$TMP_BIN"

# 2. Buat user sistem & direktori data
echo "==> Menyiapkan user sistem 'jellyrust' dan direktori data..."
if ! id -u jellyrust >/dev/null 2>&1; then
  useradd --system --no-create-home --shell /usr/sbin/nologin jellyrust
fi

install -d -o jellyrust -g jellyrust -m 0750 "$DATA_DIR"
install -d -o jellyrust -g jellyrust -m 0750 "$CACHE_DIR"
install -d -o root -g jellyrust -m 0750 /etc/jellyrust

# 3. Hentikan service lama jika sedang berjalan (agar aman saat upgrade)
if systemctl is-active --quiet jellyrust.service 2>/dev/null; then
  echo "==> Menghentikan layanan jellyrust.service lama sebelum memperbarui binary..."
  systemctl stop jellyrust.service
fi

echo "==> Memasang binary ke $INSTALL_BIN..."
install -m 0755 "$TMP_BIN" "$INSTALL_BIN"

# 4. Buat file environment jika belum ada
if [[ ! -f "$ENV_FILE" ]]; then
  SECRET="$(od -An -tx1 -N24 /dev/urandom | tr -d ' \n')"
  cat > "$ENV_FILE" <<EOF
# JellyRust Server Configuration — Armbian STB 1GB RAM (Direct Play Only)
JELLYRUST_BIND=0.0.0.0:8096
JELLYRUST_SERVER_NAME=JellyRust Armbian STB

# Database SQLite & cache artwork lokal
JELLYRUST_DATABASE_URL=sqlite://${DATA_DIR}/jellyrust.db?mode=rwc
JELLYRUST_ARTWORK_DIR=${CACHE_DIR}

# JWT Secret acak (otomatis dibuat oleh installer.sh)
JELLYRUST_JWT_SECRET=${SECRET}

# Transcoding dimatikan agar ringan di STB 1GB RAM
JELLYRUST_ENABLE_TRANSCODING=false

# Optimasi RAM & thread untuk CPU ARM STB
JELLYRUST_WORKER_THREADS=2
JELLYRUST_DB_MAX_CONNS=4
JELLYRUST_MAX_CONCURRENT_STREAMS=6
JELLYRUST_STREAM_CHUNK_BYTES=32768

# Ekstraksi thumbnail otomatis dari sumber publik (TVMaze & iTunes, tanpa API key)
JELLYRUST_FETCH_ARTWORK=true
# Opsional: JELLYRUST_TMDB_API_KEY=

RUST_LOG=jellyrust_server=info,tower_http=warn
EOF
  chown root:jellyrust "$ENV_FILE"
  chmod 0640 "$ENV_FILE"
  echo "==> Konfigurasi baru dibuat di $ENV_FILE"
else
  echo "==> Menggunakan konfigurasi eksisting di $ENV_FILE"
fi

# 5. Pasang systemd service dengan batas memori aman untuk STB 1GB
echo "==> Memasang systemd unit di $SERVICE_FILE..."
cat > "$SERVICE_FILE" <<EOF
[Unit]
Description=JellyRust Native Media Server (Armbian 1GB RAM — Direct Play Only)
After=network-online.target local-fs.target
Wants=network-online.target

[Service]
Type=simple
User=jellyrust
Group=jellyrust
EnvironmentFile=${ENV_FILE}
WorkingDirectory=${DATA_DIR}
ExecStart=${INSTALL_BIN}
Restart=on-failure
RestartSec=5
Nice=5

# Batas RAM agar STB 1GB tidak pernah hang/OOM
MemoryHigh=128M
MemoryMax=256M
TasksMax=32
LimitNOFILE=4096

NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ReadWritePaths=${DATA_DIR} ${CACHE_DIR}

[Install]
WantedBy=multi-user.target
EOF

chmod 0644 "$SERVICE_FILE"

echo "==> Mengaktifkan dan menjalankan jellyrust.service via systemctl..."
systemctl daemon-reload
systemctl enable jellyrust.service
systemctl restart jellyrust.service

sleep 1.5
echo ""
echo "==> Status layanan:"
systemctl --no-pager --lines=8 status jellyrust.service || true

echo ""
echo "==> Cek endpoint /health:"
if command -v curl >/dev/null 2>&1; then
  curl -sS http://127.0.0.1:8096/health || echo "(server sedang warming up...)"
  echo ""
fi

STB_IP="$(hostname -I 2>/dev/null | awk '{print $1}')"
PID="$(systemctl show -p MainPID --value jellyrust.service 2>/dev/null || true)"
if [[ -n "$PID" && "$PID" != "0" ]]; then
  RSS_KB="$(ps -o rss= -p "$PID" 2>/dev/null | tr -d ' ' || true)"
  if [[ -n "$RSS_KB" ]]; then
    echo "==> Penggunaan RAM aktual (RSS): ${RSS_KB} KB"
  fi
fi

echo "============================================================"
echo " Instalasi selesai! JellyRust Server sudah berjalan."
echo " Alamat Server : http://${STB_IP:-<IP-STB-ANDA>}:8096"
echo " Config        : ${ENV_FILE}"
echo " Logs          : journalctl -u jellyrust -f"
echo "============================================================"
