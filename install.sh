#!/bin/sh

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

latest_tag() {
  if command -v curl >/dev/null 2>&1; then
    curl -sI "$releases/latest" 2>/dev/null
  else
    wget -S --spider --max-redirect=0 "$releases/latest" 2>&1 || true
  fi | awk 'tolower($1) == "location:" { sub(/\r$/, "", $2); n = split($2, p, "/"); print p[n] }' | tail -n 1
}

skill_command="npx skills add hungnb94/jira-cli --skill jira-attachments"

install_skill() {
  tag=${JAT_VERSION:-$(latest_tag)}
  [ -n "$tag" ] || { say "could not resolve the release tag; install the skill with: $skill_command"; return 0; }
  skill_dir=${CLAUDE_CONFIG_DIR:-$HOME/.claude}/skills/jira-attachments
  url="https://raw.githubusercontent.com/hungnb94/jira-cli/$tag/skills/jira-attachments/SKILL.md"
  if fetch "$url" "$tmp/SKILL.md" && mkdir -p "$skill_dir" && cp "$tmp/SKILL.md" "$skill_dir/SKILL.md"; then
    say "installed the jira-attachments skill to $skill_dir/SKILL.md"
  else
    say "could not install the skill from $url; install it with: $skill_command"
  fi
}

ask_skill() {
  case "${JAT_INSTALL_SKILL:-}" in
    1) install_skill; return 0 ;;
    0) return 0 ;;
  esac
  tty=${JAT_TTY:-/dev/tty}
  ( : <"$tty" ) 2>/dev/null || return 0
  printf 'Cài agent skill jira-attachments cho Claude Code? [y/N] '
  answer=
  read -r answer <"$tty" || true
  case "$answer" in
    y | Y) install_skill ;;
    *) say "skipped the skill; install it later with: $skill_command" ;;
  esac
}

main() {
  set -eu
  releases=https://github.com/hungnb94/jira-cli/releases
  target=$(detect_target)
  asset="jat-$target.tar.gz"
  dir=${JAT_INSTALL_DIR:-$HOME/.local/bin}
  if [ -n "${JAT_VERSION:-}" ]; then
    base="$releases/download/$JAT_VERSION"
  else
    base="$releases/latest/download"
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
  if ! { cp "$tmp/unpack/jat" "$dir/jat.new" && mv -f "$dir/jat.new" "$dir/jat"; }; then
    rm -f "$dir/jat.new"
    err "could not install jat into $dir"
  fi

  say "installed $("$dir/jat" --version 2>/dev/null || echo jat) to $dir/jat"
  case ":$PATH:" in
    *":$dir:"*) ;;
    *) say "$dir is not on your PATH; add it with: export PATH=\"$dir:\$PATH\"" ;;
  esac
  ask_skill
}

main "$@"
