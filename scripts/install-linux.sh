#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${HOME}/.local/bin"
SHARE_DIR="${HOME}/.local/share/beam"
APP_DIR="${HOME}/.local/share/applications"
ICON_ROOT="${HOME}/.local/share/icons/hicolor"
SYSTEMD_DIR="${HOME}/.config/systemd/user"

echo "==> Building Beam Engine (release)..."
if [[ -f "${REPO_DIR}/Cargo.toml" ]]; then
  (cd "${REPO_DIR}" && cargo build --release -p beam-engine)
  ENGINE_SRC="${REPO_DIR}/target/release/beam-engine"
elif [[ -f "${REPO_DIR}/beam-engine" ]]; then
  ENGINE_SRC="${REPO_DIR}/beam-engine"
else
  echo "Error: Could not find Cargo.toml or prebuilt beam-engine binary." >&2
  exit 1
fi

echo "==> Installing binaries and UI assets..."
mkdir -p "${BIN_DIR}" "${SHARE_DIR}" "${APP_DIR}" "${SYSTEMD_DIR}"
install -m 755 "${ENGINE_SRC}" "${BIN_DIR}/beam-engine"
install -m 755 "${REPO_DIR}/beam-app.py" "${SHARE_DIR}/beam-app.py"
ln -sf "${SHARE_DIR}/beam-app.py" "${BIN_DIR}/beam"

rm -rf "${SHARE_DIR}/ui" "${SHARE_DIR}/assets"
cp -r "${REPO_DIR}/ui" "${SHARE_DIR}/ui"
cp -r "${REPO_DIR}/assets" "${SHARE_DIR}/assets"

echo "==> Installing desktop icons and launcher..."
mkdir -p "${ICON_ROOT}/scalable/apps" \
         "${ICON_ROOT}/128x128/apps" \
         "${ICON_ROOT}/256x256/apps" \
         "${ICON_ROOT}/512x512/apps"

cp "${REPO_DIR}/assets/beam.svg" "${ICON_ROOT}/scalable/apps/beam.svg"
cp "${REPO_DIR}/assets/beam-128.png" "${ICON_ROOT}/128x128/apps/beam.png"
cp "${REPO_DIR}/assets/beam-256.png" "${ICON_ROOT}/256x256/apps/beam.png"
cp "${REPO_DIR}/assets/beam-512.png" "${ICON_ROOT}/512x512/apps/beam.png"
gtk-update-icon-cache -f -t "${ICON_ROOT}" >/dev/null 2>&1 || true

cat > "${APP_DIR}/beam.desktop" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=Beam
GenericName=File Sharing
Comment=Send files to nearby computers and phones
Exec=${BIN_DIR}/beam %F
Icon=beam
Terminal=false
Categories=Network;FileTransfer;Utility;
Keywords=AirDrop;Share;Transfer;WiFi;iPhone;Mac;Beam;
StartupNotify=true
StartupWMClass=io.beam.App
EOF
cp "${APP_DIR}/beam.desktop" "${APP_DIR}/io.beam.App.desktop"
update-desktop-database "${APP_DIR}" >/dev/null 2>&1 || true

cat > "${SYSTEMD_DIR}/beam-engine.service" <<EOF
[Unit]
Description=Beam file sharing
After=network.target

[Service]
Type=simple
Environment=BEAM_ROOT=${SHARE_DIR}
ExecStart=${BIN_DIR}/beam-engine
Restart=on-failure
RestartSec=2

[Install]
WantedBy=default.target
EOF

systemctl --user daemon-reload || true
systemctl --user enable beam-engine.service || true
systemctl --user restart beam-engine.service || true

echo ""
echo "Beam is installed."
echo "  Open it from the applications menu, or run: ${BIN_DIR}/beam"
if ! python3 -c 'import gi; gi.require_version("WebKit2", "4.1")' 2>/dev/null; then
  echo "  For its own window it needs GTK and WebKit; until then it opens in the browser:"
  echo "    Ubuntu, Debian: sudo apt install python3-gi gir1.2-gtk-3.0 gir1.2-webkit2-4.1"
  echo "    Fedora:         sudo dnf install python3-gobject gtk3 webkit2gtk4.1"
  echo "    Arch:           sudo pacman -S python-gobject gtk3 webkit2gtk-4.1"
fi
echo "  With a firewall, open Beam's ports. For ufw:"
echo "    sudo ufw allow 28005/tcp && sudo ufw allow 47820"
