#!/usr/bin/env bash
set -euo pipefail

REPO="radjathaher/elevenlabs-cli"
BIN="elevenlabs"
VERSION="${ELEVENLABS_CLI_VERSION:-latest}"
OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
ARCH="$(uname -m)"
case "$OS" in darwin|linux) ;; *) echo "unsupported OS: $OS" >&2; exit 1 ;; esac
case "$ARCH" in arm64|aarch64) ARCH="aarch64" ;; x86_64|amd64) ARCH="x86_64" ;; *) echo "unsupported arch: $ARCH" >&2; exit 1 ;; esac
api_url="https://api.github.com/repos/${REPO}/releases/latest"
if [[ "$VERSION" != "latest" ]]; then api_url="https://api.github.com/repos/${REPO}/releases/tags/${VERSION}"; fi
PYTHON_BIN="${PYTHON_BIN:-$(command -v python3 || command -v python || true)}"
[ -n "$PYTHON_BIN" ] || { echo "python is required" >&2; exit 1; }
asset_url=$(API_URL="$api_url" OS_NAME="$OS" ARCH_NAME="$ARCH" "$PYTHON_BIN" - <<'PY'
import json, os, sys, urllib.request
with urllib.request.urlopen(os.environ['API_URL']) as f: data=json.load(f)
suffix=f"{os.environ['OS_NAME']}-{os.environ['ARCH_NAME']}.tar.gz"
for a in data.get('assets', []):
    if a.get('name','').endswith(suffix):
        print(a.get('browser_download_url')); sys.exit(0)
PY
)
[ -n "$asset_url" ] || { echo "no release asset for ${OS}-${ARCH}" >&2; exit 1; }
tmp_dir="$(mktemp -d)"; trap 'rm -rf "$tmp_dir"' EXIT
curl -fsSL "$asset_url" -o "$tmp_dir/${BIN}.tar.gz"
tar -xzf "$tmp_dir/${BIN}.tar.gz" -C "$tmp_dir"
install_dir="${BIN_DIR:-}"; [ -n "$install_dir" ] || { [ -w /usr/local/bin ] && install_dir=/usr/local/bin || install_dir="$HOME/.local/bin"; }
mkdir -p "$install_dir"
install -m 755 "$tmp_dir/${BIN}" "$install_dir/${BIN}"
echo "installed: $install_dir/${BIN}"
