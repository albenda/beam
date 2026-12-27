#!/usr/bin/env bash
# Optional and experimental: installs owlyd, the system service that lets Beam talk to the
# AirDrop feature of nearby iPhones and Macs. It needs root, and a Wi-Fi card whose driver
# allows it. Run from a clone of the repository:
#   ./scripts/install-airdrop-linux.sh            install
#   ./scripts/install-airdrop-linux.sh remove     take it all out again
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

SRC=vendor/owlyd/packaging
FILES=(
  "target/release/owlyd|/usr/lib/owly/owlyd|755"
  "$SRC/owlyd.service|/usr/lib/systemd/system/owlyd.service|644"
  "$SRC/io.github.t4t5.Owly.conf|/usr/share/dbus-1/system.d/io.github.t4t5.Owly.conf|644"
  "$SRC/io.github.t4t5.Owly.service|/usr/share/dbus-1/system-services/io.github.t4t5.Owly.service|644"
  "$SRC/io.github.t4t5.Owly.policy|/usr/share/polkit-1/actions/io.github.t4t5.Owly.policy|644"
  "$SRC/90-owly-unmanaged.conf|/usr/lib/NetworkManager/conf.d/90-owly-unmanaged.conf|644"
  "$SRC/10-owly-awdl0.link|/usr/lib/systemd/network/10-owly-awdl0.link|644"
)

if [[ "${1:-}" == remove ]]; then
  sudo systemctl stop owlyd.service || true
  for entry in "${FILES[@]}"; do
    IFS='|' read -r _ dest _ <<<"$entry"
    sudo rm -f "$dest"
  done
else
  cargo build --release -p owlyd
  for entry in "${FILES[@]}"; do
    IFS='|' read -r from dest mode <<<"$entry"
    sudo install -D -m "$mode" "$from" "$dest"
  done
fi

sudo systemctl daemon-reload
sudo systemctl reload dbus.service || true
sudo systemctl reload NetworkManager.service || true
echo "Done. Quit Beam and open it again."
