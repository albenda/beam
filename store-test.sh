#!/bin/bash
# What the App Center of a stock Ubuntu does with a downloaded .deb.
set -x
mkdir -p out dl
sudo apt-get update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq packagekit packagekit-tools xvfb imagemagick x11-utils dbus-x11 openbox polkitd xdg-utils desktop-file-utils >/dev/null
snap list
sudo snap install snap-store
snap info snap-store | head -30
(cd dl; curl -fsSLO https://github.com/albenda/beam/releases/latest/download/Beam-Linux-x86_64.deb; apt-get download hello; curl -fsSLo code.deb "https://code.visualstudio.com/sha/download?build=stable&os=linux-deb-x64" || true; ls -l)
sudo loginctl enable-linger "$USER"; sleep 2
export XDG_RUNTIME_DIR=/run/user/$(id -u) DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus DISPLAY=:9
export XDG_CURRENT_DESKTOP=ubuntu:GNOME XDG_SESSION_TYPE=x11 LIBGL_ALWAYS_SOFTWARE=1
Xvfb :9 -screen 0 1280x860x24 +extension GLX & sleep 2
openbox &
xdg-mime query default application/vnd.debian.binary-package
head -40 /var/lib/snapd/desktop/applications/snap-store*.desktop
for f in dl/Beam*.deb dl/hello*.deb dl/code.deb; do echo "== PackageKit $f"; timeout 60 pkcon -p get-details-local "$PWD/$f" 2>&1 | tail -15; done
i=0
for f in none dl/hello*.deb dl/Beam*.deb dl/code.deb; do
  i=$((i+1)); n=$i-$(basename "$f" .deb); a=(); [ "$f" = none ] || a=("$PWD/$f")
  snap run snap-store "${a[@]}" > "out/$n.log" 2>&1 & p=$!
  sleep 25; import -window root "out/$n.png"
  if kill -0 $p 2>/dev/null; then echo "RESULT $n alive"; else wait $p; echo "RESULT $n exited $?"; fi
  pkill -f snap-store; sleep 3; echo "--- $n"; tail -25 "out/$n.log"
done
sudo journalctl --no-pager -n 600 | grep -i "packagekit\|snap-store\|segfault\|DENIED\|polkit" | tail -60 > out/journal.log
tail -40 out/journal.log
echo "== install the way the store does"
sudo timeout 300 pkcon -y -p --allow-untrusted install-local "$PWD"/dl/Beam*.deb 2>&1 | tail -15
dpkg -s beam | head -3
(timeout 20 beam > out/beam.log 2>&1 & sleep 15; import -window root out/9-beam.png)
cat out/beam.log
true
