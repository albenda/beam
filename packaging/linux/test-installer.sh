#!/usr/bin/env bash
# On GitHub: unpacks the download, presses Install and then Open Beam. Runs inside xvfb-run.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
SCREENS="$PWD/dist/screens"
mkdir -p "$SCREENS"
shot() { import -window root "$SCREENS/$1.png"; }
WORK="$(mktemp -d)"
tar -xzf dist/Beam-Linux.tar.gz -C "$WORK"
[[ "$(file -b --mime-type "$WORK/Beam-Linux/Install Beam")" == application/x-executable ]]
# Nobody can type a password here. The question itself is part of the system, not of Beam.
echo 'polkit.addRule(function() { return polkit.Result.YES; });' | sudo tee /etc/polkit-1/rules.d/00-test.rules > /dev/null 2>&1 || true
printf '[test]\nIdentity=unix-user:*\nAction=*\nResultAny=yes\nResultInactive=yes\nResultActive=yes\n' \
  | sudo tee /etc/polkit-1/localauthority/50-local.d/test.pkla > /dev/null 2>&1 || true
sudo systemctl restart polkit
openbox & sleep 1
# An older Beam from the script, which the installer has to replace.
mkdir -p ~/.local/share/beam ~/.local/bin
touch ~/.local/share/beam/beam-app.py ~/.local/bin/beam-engine
BEAM_LANG=he "$WORK/Beam-Linux/Install Beam" & sleep 3; shot 1-hebrew; pkill -f installer.py
"$WORK/Beam-Linux/Install Beam" & sleep 3; shot 2-start
timeout 5 xdotool key Return; sleep 1; shot 3-installing
for _ in $(seq 60); do dpkg -s beam > /dev/null 2>&1 && ! pgrep -f install-beam > /dev/null && break; sleep 2; done
sleep 2; shot 4-installed
dpkg -s beam | grep -q "^Status: install ok installed"
[[ ! -e ~/.local/bin/beam-engine && ! -e ~/.local/share/beam ]]
timeout 5 xdotool key Return; sleep 12; shot 5-beam
if ! pgrep -x beam-engine > /dev/null; then
  echo "Beam did not start. Again, with its messages:"
  timeout 15 /usr/bin/beam || true
  exit 1
fi
pkill -f /usr/bin/beam || true
