#!/bin/sh
set -eu

REPOSITORY="${PROVESPEC_REPOSITORY:-Sebuliba-Adrian/provespec}"
VERSION="${PROVESPEC_VERSION:-latest}"
INSTALL_DIR="${PROVESPEC_INSTALL_DIR:-$HOME/.local/bin}"

case "$(uname -s)" in
  Darwin) os="apple-darwin" ;;
  Linux) os="unknown-linux-gnu" ;;
  *) echo "Unsupported operating system. On Windows use install.ps1." >&2; exit 1 ;;
esac

case "$(uname -m)" in
  x86_64|amd64) arch="x86_64" ;;
  arm64|aarch64) arch="aarch64" ;;
  *) echo "Unsupported CPU architecture: $(uname -m)" >&2; exit 1 ;;
esac

asset="provespec-${arch}-${os}.tar.gz"
if [ "$VERSION" = "latest" ]; then
  url="https://github.com/${REPOSITORY}/releases/latest/download/${asset}"
else
  url="https://github.com/${REPOSITORY}/releases/download/${VERSION}/${asset}"
fi

tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT INT TERM
if [ -n "${PROVESPEC_ARCHIVE:-}" ]; then
  cp "$PROVESPEC_ARCHIVE" "$tmp_dir/$asset"
else
  curl --proto '=https' --tlsv1.2 -fsSL "$url" -o "$tmp_dir/$asset"
fi
tar -xzf "$tmp_dir/$asset" -C "$tmp_dir"
mkdir -p "$INSTALL_DIR"
install -m 0755 "$tmp_dir/provespec" "$INSTALL_DIR/provespec"

echo "Installed provespec to $INSTALL_DIR/provespec"
case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) echo "Add $INSTALL_DIR to PATH, then run: provespec doctor" ;;
esac
