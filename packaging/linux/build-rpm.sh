#!/usr/bin/env bash
# Builds dist/Beam-Linux-x86_64.rpm, for Fedora and openSUSE, from the files of the .deb.
# Run build-deb.sh first. Needs rpmbuild.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' engine/Cargo.toml | head -1)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
FILES="$WORK/files"
dpkg-deb -x dist/Beam-Linux-x86_64.deb "$FILES"
# The radio service was only tried with Debian's packages of the parts it needs.
rm -rf "$FILES"/usr/lib/{owly,NetworkManager,systemd/system,systemd/network} "$FILES"/usr/share/{dbus-1,polkit-1}

cat > "$WORK/beam.spec" <<EOF
Name: beam
Version: $VERSION
Release: 1
Summary: Send files between computers and phones on your own network
License: MIT
URL: https://github.com/albenda/beam
# The names differ between Fedora and openSUSE.
Requires: python3
Requires: (python3-gobject or python3-gobject-Gdk or python313-gobject-Gdk)
Requires: (gtk3 or typelib-1_0-Gtk-3_0)
Requires: (webkit2gtk4.1 or typelib-1_0-WebKit2-4_1)
AutoReqProv: no

%description
Encrypted transfers between Linux, Windows and Mac computers, and a QR code
for any phone, with no phone app, account or cloud.

%install
cp -a "$FILES/." "%{buildroot}/"

%post
pkill -x beam-engine 2>/dev/null || :

%preun
if [ \$1 -eq 0 ]; then pkill -x beam-engine 2>/dev/null || :; fi

%files
/usr/bin/beam
/usr/bin/beam-engine
/usr/share/beam
/usr/share/applications/beam.desktop
/usr/share/icons/hicolor/*/apps/beam.*
/usr/share/metainfo/io.github.albenda.beam.metainfo.xml
/usr/lib/systemd/user/beam-engine.service
/usr/share/doc/beam
EOF
rpmbuild -bb --quiet --target x86_64 \
  --define "_topdir $WORK/rpm" --define "_build_id_links none" --define "__os_install_post %{nil}" "$WORK/beam.spec"
cp "$WORK"/rpm/RPMS/x86_64/beam-*.rpm dist/Beam-Linux-x86_64.rpm
echo "Built dist/Beam-Linux-x86_64.rpm ($VERSION)"
