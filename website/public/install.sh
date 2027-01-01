#!/bin/sh
# Viyal Installer for Linux / macOS
# Usage: curl -fsSL https://solitary-flower-2058.ap-raja1234.workers.dev/install.sh | sh
set -eu

REPO="bytebunkers/viyal"
INSTALL_DIR="${HOME}/.viyal"
BIN_DIR="${INSTALL_DIR}/bin"

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
  Linux) ASSET_MATCH="linux.tar.gz" ;;
  Darwin)
    if [ "$ARCH" = "arm64" ]; then
      ASSET_MATCH="macos-silicon.tar.gz"
    else
      ASSET_MATCH="macos-intel.tar.gz"
    fi
    ;;
  *)
    echo "Unsupported OS: $OS" >&2
    exit 1
    ;;
esac

echo "Fetching latest Viyal release from GitHub..."
API_JSON="$(curl -fsSL "https://api.github.com/repos/${REPO}/releases/latest")"
TAG="$(printf '%s' "$API_JSON" | grep -m1 '"tag_name":' | sed -E 's/.*"([^"]+)".*/\1/')"
URL="$(printf '%s' "$API_JSON" | grep -oE '"browser_download_url": *"[^"]*'"${ASSET_MATCH}"'"' | head -n1 | sed -E 's/.*"([^"]+)".*/\1/')"

if [ -z "$URL" ]; then
  echo "No release asset matching '${ASSET_MATCH}' found for ${TAG}." >&2
  exit 1
fi

TMP_ARCHIVE="$(mktemp)"
trap 'rm -f "$TMP_ARCHIVE"' EXIT

echo "Downloading Viyal ${TAG}..."
curl -fsSL "$URL" -o "$TMP_ARCHIVE"

rm -rf "$INSTALL_DIR"
mkdir -p "$BIN_DIR"
tar -xzf "$TMP_ARCHIVE" -C "$INSTALL_DIR"

if [ -f "${INSTALL_DIR}/viyal" ]; then
  mv "${INSTALL_DIR}/viyal" "${BIN_DIR}/viyal"
  chmod +x "${BIN_DIR}/viyal"
fi

echo ""
echo "Viyal ${TAG} installed to ${BIN_DIR}/viyal"
case ":${PATH}:" in
  *":${BIN_DIR}:"*) ;;
  *)
    echo "Add the following line to your shell profile (~/.bashrc, ~/.zshrc):"
    echo "  export PATH=\"${BIN_DIR}:\$PATH\""
    ;;
esac
echo "Run: viyal --version"
