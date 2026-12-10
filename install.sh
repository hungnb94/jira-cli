#!/bin/sh
# Installs the jat binary from GitHub Releases:
#   curl -fsSL https://raw.githubusercontent.com/hungnb94/jira-cli/main/install.sh | sh
# JAT_INSTALL_DIR overrides the target directory (default: $HOME/.local/bin).
# JAT_VERSION pins a release tag (default: latest).

set -eu

REPO_RELEASES=https://github.com/hungnb94/jira-cli/releases

say() {
  printf 'jat-install: %s\n' "$*"
}

err() {
  printf 'jat-install: error: %s\n' "$*" >&2
  exit 1
}

detect_target() {
  os=$(uname -s)
  cpu=$(uname -m)
  case "$os/$cpu" in
    Darwin/arm64 | Darwin/aarch64) echo aarch64-apple-darwin ;;
    Darwin/x86_64) echo x86_64-apple-darwin ;;
    Linux/x86_64 | Linux/amd64) echo x86_64-unknown-linux-musl ;;
    Linux/aarch64 | Linux/arm64) echo aarch64-unknown-linux-musl ;;
    *) err "no prebuilt jat for OS '$os' and CPU '$cpu'" ;;
  esac
}

fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$2" "$1"
  else
    err "need curl or wget to download jat"
  fi
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d ' ' -f 1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d ' ' -f 1
  else
    err "need sha256sum or shasum to verify the download"
  fi
}

main() {
  target=$(detect_target)
  asset="jat-$target.tar.gz"
  dir=${JAT_INSTALL_DIR:-$HOME/.local/bin}
  if [ -n "${JAT_VERSION:-}" ]; then
    base="$REPO_RELEASES/download/$JAT_VERSION"
  else
    base="$REPO_RELEASES/latest/download"
  fi

  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  trap 'exit 1' HUP INT TERM

  say "downloading $base/$asset"
  fetch "$base/$asset" "$tmp/$asset" || err "download failed: $base/$asset"
  fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" || err "download failed: $base/SHA256SUMS"

  expected=$(awk -v name="$asset" '$2 == name { print $1 }' "$tmp/SHA256SUMS")
  [ -n "$expected" ] || err "SHA256SUMS has no line for $asset"
  actual=$(sha256_of "$tmp/$asset")
  [ "$actual" = "$expected" ] || err "checksum mismatch for $asset (expected $expected, got $actual)"

  mkdir "$tmp/unpack"
  tar -xzf "$tmp/$asset" -C "$tmp/unpack" jat
  chmod 755 "$tmp/unpack/jat"
  mkdir -p "$dir"
  cp "$tmp/unpack/jat" "$dir/jat.new"
  mv -f "$dir/jat.new" "$dir/jat"

  say "installed $("$dir/jat" --version 2>/dev/null || echo jat) to $dir/jat"
  case ":$PATH:" in
    *":$dir:"*) ;;
    *) say "$dir is not on your PATH; add it with: export PATH=\"$dir:\$PATH\"" ;;
  esac
}

main "$@"
