#!/bin/bash
# Boots the desktop image that Ubuntu publishes, without installing it, and uses it like a person.
set -x
V=$1; mkdir -p out www/ci dist
sudo chmod 666 /dev/kvm; df -h / /mnt | cat
sudo mkdir -p /mnt/iso; sudo chown $USER /mnt/iso
( sudo apt-get update -qq; sudo apt-get install -y -qq qemu-system-x86 qemu-system-gui qemu-utils ovmf >/dev/null ) &
f=$(curl -fsSL https://releases.ubuntu.com/$V/ | grep -o 'ubuntu-[0-9.]*-desktop-amd64.iso' | sort -V | tail -1)
curl -fsSL -o /mnt/iso/u.iso https://releases.ubuntu.com/$V/$f & wait
B=https://github.com/albenda/beam/releases/latest/download
curl -fsSL -o dist/Beam-Linux-x86_64.deb $B/Beam-Linux-x86_64.deb; curl -fsSL -o dist/Beam-Linux-x86_64.rpm $B/Beam-Linux-x86_64.rpm
bash packaging/linux/build-installer.sh; cp dist/*.deb dist/Beam-Linux.tar.gz www/
mkdir -p m; sudo mount -o loop,ro /mnt/iso/u.iso m; cp m/casper/vmlinuz m/casper/initrd . ; sudo umount m
echo 'instance-id: beam' > www/ci/meta-data; : > www/ci/vendor-data
cat > www/ci/user-data <<'U'
#cloud-config
runcmd:
  - [sh, -c, "python3 -c \"import urllib.request as u;open('/run/agent.py','wb').write(u.urlopen('http://10.0.2.2:8000/agent.py').read())\"; systemd-run --unit=agent python3 /run/agent.py"]
U
cp vm/agent.py www/
python3 vm/drive.py "$V"
true
