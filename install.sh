#!/bin/sh
# Install or update Hostdeck on macOS (Apple Silicon):
#   curl -fsSL https://raw.githubusercontent.com/AkhlaqShaikh1/hostdeck/main/install.sh | sh
# curl sets no quarantine flag, so the ad-hoc signed app is not killed at launch.
# Set HOSTDECK_DIR to install somewhere other than /Applications.
set -eu

asset=Hostdeck_aarch64.app.tar.gz
url=https://github.com/AkhlaqShaikh1/hostdeck/releases/latest/download/$asset
dir=${HOSTDECK_DIR:-/Applications}

[ "$(uname -s)" = Darwin ] || { echo "This installer is for macOS. Get Hostdeck for other systems from https://github.com/AkhlaqShaikh1/hostdeck/releases" >&2; exit 1; }
[ "$(uname -m)" = arm64 ] || { echo "Hostdeck for macOS is built for Apple Silicon only." >&2; exit 1; }
if [ ! -w "$dir" ]; then
  dir=$HOME/Applications
  mkdir -p "$dir"
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "Downloading $url"
curl -fL --proto =https --proto-redir =https -o "$tmp/$asset" "$url"
curl -fsSL --proto =https --proto-redir =https -o "$tmp/$asset.sha256" "$url.sha256"
(cd "$tmp" && shasum -a 256 -c "$asset.sha256")
tar -xzf "$tmp/$asset" -C "$tmp"
[ -d "$tmp/Hostdeck.app" ] || { echo "The download does not contain Hostdeck.app" >&2; exit 1; }

rm -rf "$dir/Hostdeck.app"
mv "$tmp/Hostdeck.app" "$dir/Hostdeck.app"
echo "Installed $dir/Hostdeck.app"
echo "MCP clients can run: $dir/Hostdeck.app/Contents/MacOS/hostdeck mcp"
