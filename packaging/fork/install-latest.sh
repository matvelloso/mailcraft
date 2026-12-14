#!/bin/sh
# One-line installer for the latest MailCraft release from matvelloso/mailcraft (macOS & Linux).
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.sh | sh -s -- preview
#   curl -fsSL https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.sh | sh -s -- pinned
#   curl -fsSL https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.sh | sh -s -- v0.47.0
#   curl -fsSL https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.sh | sh -s -- rollback
set -eu
umask 077

repo='matvelloso/mailcraft'
api="https://api.github.com/repos/$repo"
dl_base="https://github.com/$repo/releases/download"

fail() { echo "$1" >&2; exit 1; }

mode=${1:-${MAILCRAFT_CHANNEL:-auto}}
explicit_channel=${2:-}
requested_tag=''

case "$mode" in
  auto|stable|preview|pinned|rollback) ;;
  v[0-9]*.[0-9]*.[0-9]*)
    requested_tag="$mode"
    mode=${explicit_channel:-pinned}
    case "$mode" in
      pinned|stable|preview) ;;
      *) fail 'Expected channel pinned, stable or preview as second argument' ;;
    esac
    ;;
  *) fail 'Expected auto, stable, preview, pinned, rollback, or a release tag (e.g. v0.47.0)' ;;
esac

case "$(uname -s)" in
  Darwin)
    base="$HOME/Applications"
    app="$base/MailCraft.app"
    platform='macos-universal.zip'
    ;;
  Linux)
    base="$HOME/.local/opt"
    app="$base/mailcraft"
    case "$(uname -m)" in
      x86_64) platform='linux-x64.tar.gz' ;;
      aarch64|arm64) platform='linux-arm64.tar.gz' ;;
      *) fail 'Unsupported CPU architecture' ;;
    esac
    ;;
  *) fail 'Unsupported OS (use install-latest.ps1 on Windows)' ;;
esac

marker="$base/.mailcraft-channel"
backup="$base/.mailcraft-previous"
mkdir -p "$base"
lock="$base/.mailcraft-installing"
mkdir "$lock" || fail 'Another installation is running. Check the installation folder.'

stage=''
cleanup() {
  if [ -n "$stage" ]; then
    # A signal between the two renames must not discard the last working app.
    if [ -d "$stage/old" ] && [ ! -e "$app" ]; then mv "$stage/old" "$app"; fi
    if [ -d "$stage/old" ]; then
      echo "Previous installation retained at $stage/old" >&2
    else
      rm -rf "$stage"
    fi
  fi
  rmdir "$lock"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

stage=$(mktemp -d "$base/.mailcraft-stage.XXXXXXXX")
if [ -L "$app" ] || [ -L "$marker" ] || [ -L "$backup" ]; then fail 'Unexpected installation symlink'; fi
if [ -e "$app" ] && [ ! -f "$marker" ]; then fail "Unmanaged installation at $app. Move it aside first."; fi
if [ -e "$backup" ] && [ ! -f "$marker" ]; then fail "Unexpected backup at $backup"; fi

extract_tags() {
  awk '{ gsub(/"tag_name"[[:space:]]*:[[:space:]]*"/, "\nTAG:"); print }' "$1" \
    | sed -n 's/^TAG:\([^"]*\)".*/\1/p'
}

valid_tag() {
  printf '%s\n' "$1" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9.]+)?$'
}

fetch_latest_tag() {
  meta="$stage/release.json"
  tags="$stage/tags"
  if [ "$mode" != preview ]; then
    if curl -q -fsSL --proto '=https' --retry 2 \
      -H 'Accept: application/vnd.github+json' \
      -H 'User-Agent: MailCraft-Installer' \
      -o "$meta" "$api/releases/latest" 2>/dev/null; then
      extract_tags "$meta" > "$tags"
      while IFS= read -r candidate; do
        if valid_tag "$candidate"; then
          case "$candidate" in
            *-*) ;;
            *) printf '%s\n' "$candidate"; return 0 ;;
          esac
        fi
      done < "$tags"
    fi
    if [ "$mode" = stable ]; then
      fail "No stable release published yet in $repo (try passing 'preview')"
    fi
  fi
  curl -q -fsSL --proto '=https' --retry 2 \
    -H 'Accept: application/vnd.github+json' \
    -H 'User-Agent: MailCraft-Installer' \
    -o "$meta" "$api/releases?per_page=30" \
    || fail "Could not fetch releases from $repo"
  extract_tags "$meta" > "$tags"
  while IFS= read -r candidate; do
    if valid_tag "$candidate"; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done < "$tags"
  fail "No MailCraft release found in $repo"
}

if [ "$mode" = rollback ]; then
  [ -d "$backup" ] && [ -f "$marker" ] || fail 'No previous installation'
  channel=pinned
  next="$backup"
else
  if [ -n "$requested_tag" ]; then
    valid_tag "$requested_tag" || fail "Invalid release tag: $requested_tag"
    tag="$requested_tag"
  else
    tag=$(fetch_latest_tag)
  fi
  case "$mode" in
    auto)
      case "$tag" in
        *-*) channel=preview ;;
        *) channel=stable ;;
      esac
      ;;
    stable)
      case "$tag" in *-*) fail 'A preview release cannot start the stable channel' ;; esac
      channel=stable
      ;;
    preview|pinned)
      channel="$mode"
      ;;
  esac

  asset="mailcraft-$tag-$platform"
  sums="$stage/SHA256SUMS.txt"
  archive="$stage/$asset"
  echo "Installing MailCraft $tag ($asset)..."
  curl -q -fsSL --proto '=https' --retry 2 -o "$sums" "$dl_base/$tag/SHA256SUMS.txt" \
    || fail "Could not download SHA256SUMS.txt for $tag"
  digest=$(awk -v f="$asset" '
    {
      sub(/\r$/, "")
      h = $1
      sub(/^[[:space:]]*[^[:space:]]+[[:space:]]+/, "")
      sub(/^\*/, "")
      if ($0 == f && length(h) == 64 && h ~ /^[0-9a-fA-F]+$/) { print tolower(h) }
    }
  ' "$sums" | sort -u)
  digest_lines=$(printf '%s\n' "$digest" | awk 'NF { n++ } END { print n + 0 }')
  [ "$digest_lines" = 1 ] || fail "SHA256SUMS.txt for $tag does not contain a unique checksum for $asset"

  curl -q -fsSL --proto '=https' --retry 2 -o "$archive" "$dl_base/$tag/$asset" \
    || fail "Could not download $asset for $tag"
  if command -v sha256sum >/dev/null 2>&1; then
    sum=$(sha256sum < "$archive")
  else
    sum=$(shasum -a 256 < "$archive")
  fi
  actual=$(printf '%s\n' "${sum%% *}" | tr '[:upper:]' '[:lower:]')
  [ "$actual" = "$digest" ] || fail 'Checksum mismatch'

  case "$asset" in
    *.zip)
      ditto -x -k "$archive" "$stage"
      next="$stage/MailCraft.app"
      [ -d "$next" ] || fail 'Missing MailCraft.app in archive'
      codesign --verify --deep --strict "$next"
      ;;
    *)
      next="$stage/mailcraft"
      mkdir "$next"
      tar -xzf "$archive" -C "$next"
      [ -x "$next/bin/mailcraft" ] || fail 'Missing mailcraft executable'
      ;;
  esac
fi

# Disable automatic updates while swapping directories, even on interruption.
printf '%s\n' pinned > "$stage/channel"
mv -f "$stage/channel" "$marker"
if [ -d "$app" ]; then mv "$app" "$stage/old"; fi
if ! mv "$next" "$app"; then
  if [ -d "$stage/old" ]; then mv "$stage/old" "$app"; fi
  fail 'Installation failed'
fi
if [ -d "$stage/old" ]; then
  if [ -d "$backup" ]; then mv "$backup" "$stage/expired"; fi
  mv "$stage/old" "$backup"
fi
printf '%s\n' "$channel" > "$stage/channel"
mv -f "$stage/channel" "$marker"

link_cli() {
  cli_src=$1
  link_name=$2
  if [ -x "$cli_src" ]; then
    bin_dir="$HOME/.local/bin"
    mkdir -p "$bin_dir"
    ln -sf "$cli_src" "$bin_dir/$link_name"
  fi
}

case "$platform" in
  *.zip)
    link_cli "$app/Contents/MacOS/mailcraft-cli" mailcraft-cli
    if [ "${MAILCRAFT_NO_LAUNCH:-0}" != 1 ]; then open "$app"; fi
    ;;
  *)
    desktop="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
    mkdir -p "$desktop"
    # Escape the desktop entry's string layer and the Exec argument layer.
    path=$(printf '%s' "$app/bin/mailcraft" | sed 's/[%]/%%/g; s/["`$\]/\\&/g; s/\\/\\\\/g')
    printf '%s\n' '[Desktop Entry]' 'Type=Application' 'Name=MailCraft' 'Categories=Network;Email;' "Exec=\"$path\"" > "$desktop/mailcraft-fork.desktop"
    link_cli "$app/bin/mailcraft" mailcraft
    link_cli "$app/bin/mailcraft-cli" mailcraft-cli
    if [ "${MAILCRAFT_NO_LAUNCH:-0}" != 1 ]; then
      nohup "$app/bin/mailcraft" </dev/null >/dev/null 2>&1 &
    fi
    ;;
esac

echo "MailCraft installed in $app (channel: $channel)"
if [ "$channel" = stable ] || [ "$channel" = preview ]; then
  echo "Automatic updates are enabled ($channel channel from $repo)."
fi
