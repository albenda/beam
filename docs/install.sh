#!/usr/bin/env bash
# Installs Beam, or updates it. Uses the package of this Linux where there is one, so Beam
# is updated and removed like any other app; anywhere else it goes to the home folder.
set -euo pipefail

BASE="https://github.com/albenda/beam/releases/latest/download"

fetch() { # url file
  if command -v curl >/dev/null; then
    curl -fsSL --retry 3 "$1" -o "$2"
  elif command -v wget >/dev/null; then
    wget -q --tries=3 "$1" -O "$2"
  else
    echo "Beam needs curl or wget to download." >&2
    exit 1
  fi
}

# In a function, so that a download cut in the middle runs nothing.
main() {
  if [[ "$(uname -s)-$(uname -m)" != Linux-x86_64 ]]; then
    echo "This script is for 64-bit Intel or AMD Linux. Other downloads: https://github.com/albenda/beam/releases/latest" >&2
    exit 1
  fi

  local file=Beam-Linux-x86_64.tar.gz root=()
  # Whoever already has Beam in the home folder keeps it there.
  if [[ ! -x "${HOME}/.local/bin/beam-engine" ]] && { [[ ${EUID} -eq 0 ]] || command -v sudo >/dev/null; }; then
    if command -v apt-get >/dev/null; then
      file=Beam-Linux-x86_64.deb
    elif command -v dnf >/dev/null || command -v zypper >/dev/null; then
      file=Beam-Linux-x86_64.rpm
    fi
  fi
  [[ ${EUID} -eq 0 ]] || root=(sudo)

  TMP_DIR="$(mktemp -d)"
  trap 'rm -rf "${TMP_DIR}"' EXIT
  chmod 755 "${TMP_DIR}" # apt reads the file as another user

  echo "==> Downloading Beam..."
  fetch "${BASE}/${file}" "${TMP_DIR}/${file}"
  fetch "${BASE}/SHA256SUMS.txt" "${TMP_DIR}/SHA256SUMS.txt"
  (cd "${TMP_DIR}" && grep " ${file}\$" SHA256SUMS.txt | sha256sum -c --quiet -)

  if [[ "${file}" == *.tar.gz ]]; then
    tar -xzf "${TMP_DIR}/${file}" -C "${TMP_DIR}"
    bash "${TMP_DIR}/Beam-Linux-x86_64/scripts/install-linux.sh"
    return
  fi

  echo "==> Installing. Linux may ask for your password; nothing shows while you type it."
  if [[ "${file}" == *.deb ]]; then
    "${root[@]}" apt-get update -qq || true
    "${root[@]}" env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=300 "${TMP_DIR}/${file}"
  elif command -v dnf >/dev/null; then
    "${root[@]}" dnf install -y "${TMP_DIR}/${file}"
  else
    "${root[@]}" zypper --non-interactive install --allow-unsigned-rpm "${TMP_DIR}/${file}"
  fi

  echo ""
  echo "Beam is installed. Opening it now; next time, open it from your apps."
  if [[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" && ${EUID} -ne 0 ]]; then
    setsid -f beam >/dev/null 2>&1 || true
  fi
}

main "$@" </dev/null
