#!/bin/sh
# Generated for one immutable release. Also embedded in the signed desktop updater.
set -eu
umask 077
tag='@TAG@'
channel=${1:-pinned}
case "$channel" in pinned|stable|preview|rollback) ;; *) echo 'Expected pinned, stable, preview or rollback' >&2; exit 1;; esac
case "$(uname -s)" in
  Darwin)
    base="$HOME/Applications"
    app="$base/MailCraft.app"
    asset=mailcraft-$tag-macos-universal.zip
    digest='@MAC@'
    ;;
  Linux)
    base="$HOME/.local/opt"
    app="$base/mailcraft"
    case "$(uname -m)" in
      x86_64) asset=mailcraft-$tag-linux-x64.tar.gz; digest='@LINUX_X64@' ;;
      aarch64|arm64) asset=mailcraft-$tag-linux-arm64.tar.gz; digest='@LINUX_ARM64@' ;;
      *) echo 'Unsupported CPU' >&2; exit 1 ;;
    esac ;;
  *) echo 'Unsupported OS' >&2; exit 1 ;;
esac
fail() { echo "$1" >&2; exit 1; }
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
if [ "$channel" = rollback ]; then
  [ -d "$backup" ] && [ -f "$marker" ] || fail 'No previous installation'
  channel=pinned
  next="$backup"
else
  if [ "$channel" = stable ]; then
    case "$tag" in *-*) fail 'A preview cannot start the stable channel';; esac
  fi
  archive="$stage/$asset"
  if [ -n "${2:-}" ]; then
    # The updater supplies an already signature-verified archive and its digest.
    cp "$2" "$archive"
    digest=$3
  else
    curl -q -fsSL --proto '=https' --retry 2 -o "$archive" "https://github.com/matvelloso/mailcraft/releases/download/$tag/$asset"
  fi
  if command -v sha256sum >/dev/null; then sum=$(sha256sum < "$archive"); else sum=$(shasum -a 256 < "$archive"); fi
  [ "${sum%% *}" = "$digest" ] || fail 'Checksum mismatch'
  case "$asset" in
    *.zip)
      ditto -x -k "$archive" "$stage"
      next="$stage/MailCraft.app"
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
# Disable automatic updates before moving either version, even on interruption.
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
  if [ -x "$1" ]; then
    mkdir -p "$HOME/.local/bin"
    ln -sf "$1" "$HOME/.local/bin/$2"
  fi
}
case "$asset" in
  *.zip)
    link_cli "$app/Contents/MacOS/mailcraft-cli" mailcraft-cli
    if [ -z "${2:-}" ] && [ "${MAILCRAFT_NO_LAUNCH:-0}" != 1 ]; then open "$app"; fi
    ;;
  *)
    desktop="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
    mkdir -p "$desktop"
    # Escape the desktop entry's string layer and the Exec argument layer.
    path=$(printf '%s' "$app/bin/mailcraft" | sed 's/[%]/%%/g; s/["`$\]/\\&/g; s/\\/\\\\/g')
    printf '%s\n' '[Desktop Entry]' 'Type=Application' 'Name=MailCraft' 'Categories=Network;Email;' "Exec=\"$path\"" > "$desktop/mailcraft-fork.desktop"
    link_cli "$app/bin/mailcraft" mailcraft
    link_cli "$app/bin/mailcraft-cli" mailcraft-cli
    if [ -z "${2:-}" ] && [ "${MAILCRAFT_NO_LAUNCH:-0}" != 1 ]; then nohup "$app/bin/mailcraft" </dev/null >/dev/null 2>&1 & fi
    ;;
esac
echo "MailCraft installed in $app ($channel)"
