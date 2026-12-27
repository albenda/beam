#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)-$(uname -m)" != Linux-x86_64 ]]; then
  echo "This script is for 64-bit Intel or AMD Linux. Other downloads: https://github.com/albenda/beam/releases/latest" >&2
  exit 1
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT
BASE="https://github.com/albenda/beam/releases/latest/download"
FILE="Beam-Linux-x86_64.tar.gz"

echo "==> Downloading Beam..."
curl -fsSL "${BASE}/${FILE}" -o "${TMP_DIR}/${FILE}"
curl -fsSL "${BASE}/SHA256SUMS.txt" -o "${TMP_DIR}/SHA256SUMS.txt"
(cd "${TMP_DIR}" && grep " ${FILE}\$" SHA256SUMS.txt | sha256sum -c --quiet -)

tar -xzf "${TMP_DIR}/${FILE}" -C "${TMP_DIR}"
bash "${TMP_DIR}/Beam-Linux-x86_64/scripts/install-linux.sh"
