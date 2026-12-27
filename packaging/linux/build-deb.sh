#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "${REPO_DIR}/engine/Cargo.toml" | head -1)"
ARCH="amd64"
OUT="${REPO_DIR}/dist/Beam-Linux-x86_64.deb"
STAGE="${REPO_DIR}/dist/deb-stage"

rm -rf "${STAGE}"
mkdir -p "${STAGE}/DEBIAN" \
         "${STAGE}/usr/bin" \
         "${STAGE}/usr/share/beam" \
         "${STAGE}/usr/share/applications" \
         "${STAGE}/usr/share/icons/hicolor/scalable/apps" \
         "${STAGE}/usr/share/icons/hicolor/128x128/apps" \
         "${STAGE}/usr/share/icons/hicolor/256x256/apps" \
         "${STAGE}/usr/share/icons/hicolor/512x512/apps" \
         "${STAGE}/usr/lib/systemd/user"

install -m 755 "${REPO_DIR}/target/release/beam-engine" "${STAGE}/usr/bin/beam-engine"
install -m 755 "${REPO_DIR}/beam-app.py" "${STAGE}/usr/bin/beam"
cp -r "${REPO_DIR}/ui" "${STAGE}/usr/share/beam/ui"
cp -r "${REPO_DIR}/assets" "${STAGE}/usr/share/beam/assets"

cp "${REPO_DIR}/assets/beam.svg" "${STAGE}/usr/share/icons/hicolor/scalable/apps/beam.svg"
cp "${REPO_DIR}/assets/beam-128.png" "${STAGE}/usr/share/icons/hicolor/128x128/apps/beam.png"
cp "${REPO_DIR}/assets/beam-256.png" "${STAGE}/usr/share/icons/hicolor/256x256/apps/beam.png"
cp "${REPO_DIR}/assets/beam-512.png" "${STAGE}/usr/share/icons/hicolor/512x512/apps/beam.png"

cat > "${STAGE}/usr/share/applications/beam.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Version=1.0
Name=Beam
GenericName=File Sharing
Comment=Send files to nearby computers and phones
Exec=/usr/bin/beam %F
Icon=beam
Terminal=false
Categories=Network;FileTransfer;Utility;
Keywords=AirDrop;Share;Transfer;WiFi;iPhone;Mac;Beam;
StartupNotify=true
StartupWMClass=io.beam.App
EOF

cat > "${STAGE}/usr/lib/systemd/user/beam-engine.service" <<'EOF'
[Unit]
Description=Beam file sharing
After=network.target

[Service]
Type=simple
Environment=BEAM_ROOT=/usr/share/beam
ExecStart=/usr/bin/beam-engine
Restart=on-failure
RestartSec=2

[Install]
WantedBy=default.target
EOF

cat > "${STAGE}/DEBIAN/control" <<EOF
Package: beam
Version: ${VERSION}
Section: net
Priority: optional
Architecture: ${ARCH}
Depends: libc6, python3, python3-gi, gir1.2-gtk-3.0, gir1.2-webkit2-4.1
Maintainer: Alon Bendavid <81591227+albenda@users.noreply.github.com>
Homepage: https://github.com/albenda/beam
Description: Send files between computers and phones on your own network
 Encrypted transfers between Linux, Windows and Mac computers, and a QR code
 for any phone, with no phone app, account or cloud.
EOF

cat > "${STAGE}/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
# An engine from before the update must not keep running; opening Beam starts the new one.
pkill -x beam-engine 2>/dev/null || true
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
fi
exit 0
EOF
chmod 755 "${STAGE}/DEBIAN/postinst"

cat > "${STAGE}/DEBIAN/prerm" <<'EOF'
#!/bin/sh
pkill -x beam-engine 2>/dev/null || true
exit 0
EOF
chmod 755 "${STAGE}/DEBIAN/prerm"

mkdir -p "${STAGE}/usr/share/doc/beam"
cp "${REPO_DIR}/LICENSE" "${STAGE}/usr/share/doc/beam/copyright"
cp "${REPO_DIR}/THIRD_PARTY_NOTICES.md" "${STAGE}/usr/share/doc/beam/"

dpkg-deb --build --root-owner-group "${STAGE}" "${OUT}"
rm -rf "${STAGE}"
echo "Built ${OUT} (${VERSION})"
