#!/usr/bin/env bash
# Builds dist/Beam-Linux.tar.gz: a folder with one program to double-click. It installs the
# .deb or the .rpm by itself, without the software store. Run after build-deb.sh and build-rpm.sh.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
DIR="$WORK/Beam-Linux" # named like the file, so that opening it makes one folder and not two
mkdir -p "$DIR/.files"
cc -Os -static -no-pie -s packaging/linux/installer/start.c -o "$DIR/Install Beam"
cp packaging/linux/installer/installer.py "$DIR/.files/"
install -m 755 packaging/linux/installer/install-beam "$DIR/.files/install-beam"
cp assets/beam-512.png "$DIR/.files/beam.png"
cp dist/Beam-Linux-x86_64.deb "$DIR/.files/beam.deb"
cp dist/Beam-Linux-x86_64.rpm "$DIR/.files/beam.rpm"
cp LICENSE "$DIR/.files/LICENSE"
chmod 755 "$DIR/Install Beam"
tar --owner=0 --group=0 --sort=name -C "$WORK" -czf dist/Beam-Linux.tar.gz Beam-Linux
echo "Built dist/Beam-Linux.tar.gz"
