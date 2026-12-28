#!/bin/sh

say() {
  printf 'jira-install: %s\n' "$*"
}

err() {
  printf 'jira-install: error: %s\n' "$*" >&2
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
    *) err "no prebuilt jira for OS '$os' and CPU '$cpu'" ;;
  esac
}

fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$2" "$1"
  else
    err "need curl or wget to download jira"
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

skill_name=jira
old_skill_name=jira-attachments
skill_command="npx skills add hungnb94/jira-cli --skill $skill_name"

install_skill() {
  [ -n "$tag" ] || { say "could not resolve the release tag; install the skill with: $skill_command"; return 0; }
  skills=${CLAUDE_CONFIG_DIR:-$HOME/.claude}/skills
  url="https://raw.githubusercontent.com/hungnb94/jira-cli/$tag/skills/$skill_name"
  if fetch_skill && mkdir -p "$skills/$skill_name" && cp "$tmp/skill/"*.md "$skills/$skill_name/"; then
    say "installed the $skill_name skill to $skills/$skill_name"
    remove_old_skill
  else
    say "could not install the skill from $url; install it with: $skill_command"
  fi
}

# Every file is downloaded before one is copied, so a failed download leaves no half skill.
fetch_skill() {
  mkdir "$tmp/skill" || return 1
  for file in SKILL.md reading.md writing.md; do
    fetch "$url/$file" "$tmp/skill/$file" || return 1
  done
}

# No trailing slash: of a symlinked skill only the link goes.
remove_old_skill() {
  old_skill=$skills/$old_skill_name
  if [ -e "$old_skill" ] || [ -L "$old_skill" ]; then
    rm -rf "$old_skill"
    say "removed the old $old_skill_name skill from $old_skill"
  fi
}

hint_old_binary() {
  old=$dir/jat
  [ -e "$old" ] || old=$(command -v jat) || return 0
  say "the old jat binary is still at $old; remove it with: rm \"$old\""
}

ask_skill() {
  case "${JIRA_INSTALL_SKILL:-}" in
    1) install_skill; return 0 ;;
    0) return 0 ;;
  esac
  tty=${JIRA_INSTALL_TTY:-/dev/tty}
  ( : <"$tty" ) 2>/dev/null || return 0
  printf 'Cài agent skill %s cho Claude Code? [y/N] ' "$skill_name"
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
  asset="jira-$target.tar.gz"
  dir=${JIRA_INSTALL_DIR:-$HOME/.local/bin}
  tag=${JIRA_VERSION:-$(latest_tag)}
  if [ -n "$tag" ]; then
    base="$releases/download/$tag"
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
  tar -xzf "$tmp/$asset" -C "$tmp/unpack" jira
  chmod 755 "$tmp/unpack/jira"
  mkdir -p "$dir"
  if ! { cp "$tmp/unpack/jira" "$dir/jira.new" && mv -f "$dir/jira.new" "$dir/jira"; }; then
    rm -f "$dir/jira.new"
    err "could not install jira into $dir"
  fi

  say "installed $("$dir/jira" --version 2>/dev/null || echo jira) to $dir/jira"
  case ":$PATH:" in
    *":$dir:"*) ;;
    *) say "$dir is not on your PATH; add it with: export PATH=\"$dir:\$PATH\"" ;;
  esac
  ask_skill
  hint_old_binary
}

main "$@"
