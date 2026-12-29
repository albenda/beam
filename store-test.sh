#!/bin/bash
# What the App Center that ships with Ubuntu does with a downloaded .deb, and the install line.
set -x
mkdir -p out dl; OUT=$PWD/out; W=$PWD
sudo apt-get update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq packagekit xvfb scrot xdotool dbus-x11 openbox polkitd xdg-utils xdg-desktop-portal xdg-desktop-portal-gtk at-spi2-core >/dev/null
sudo snap install snap-store --revision=1390 || { curl -fsSL -o ss.snap https://api.snapcraft.io/api/v1/snaps/download/gjf3IPXoRiipCu9K0kVu52f0H56fIksg_1390.snap; sudo snap install snap-store; sudo snap install --dangerous ss.snap; }
snap list snap-store; snap connections snap-store | head -40
(cd dl; curl -fsSLO https://github.com/albenda/beam/releases/latest/download/Beam-Linux-x86_64.deb; apt-get download hello)
sudo loginctl enable-linger "$USER"; sleep 2
export XDG_RUNTIME_DIR=/run/user/$(id -u) DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus DISPLAY=:9
export XDG_CURRENT_DESKTOP=ubuntu:GNOME XDG_SESSION_TYPE=x11 LIBGL_ALWAYS_SOFTWARE=1 NO_AT_BRIDGE=1
Xvfb :9 -screen 0 1280x860x24 +extension GLX & sleep 2
openbox & sleep 1
systemctl --user import-environment DISPLAY XDG_CURRENT_DESKTOP
shot() { scrot -o "$OUT/$1.png"; }
open() { snap run snap-store "$1" >> "$OUT/$2.log" 2>&1 & }
alive() { pgrep -x snap-store >/dev/null && echo "RESULT $1 alive" || echo "RESULT $1 GONE"; }
for f in hello Beam; do
  p=$(ls "$PWD"/dl/$f*.deb)
  open "$p" cold-$f; sleep 14; alive cold-$f; shot 1-cold-$f; pkill -x snap-store; sleep 2
  # The store already open, then the file, as when it stays in the background.
  snap run snap-store > "$OUT/warm-$f.log" 2>&1 & sleep 14; shot 2-warm-$f-before
  open "$p" warm-$f; sleep 14; alive warm-$f; shot 3-warm-$f-after
  open "$p" warm-$f; sleep 8; alive again-$f; shot 4-again-$f; pkill -x snap-store; sleep 2
done
tail -n 12 out/*.log
sudo journalctl --no-pager -n 900 | grep -i "PackageKit\[\|segfault\|SIGSEGV" | tail -40
echo "== the install line, without curl as on a new Ubuntu"
mkdir -p nocurl; for d in /usr/bin /usr/sbin /bin /sbin; do for b in $d/*; do n=${b##*/}; [ $n = curl ] || ln -sf "$b" nocurl/$n; done; done 2>/dev/null
time PATH=$PWD/nocurl script -qec "cat $W/install-new.sh | bash" /dev/null; dpkg -s beam | head -3
sleep 8; shot 9-beam; pgrep -a beam
echo "== a second time"; script -qec "cat $W/install-new.sh | bash" /dev/null | tail -3; pgrep -a beam
true
