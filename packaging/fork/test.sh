#!/usr/bin/env bash
# Exercise generated pinned installers and latest-release one-liners with synthetic archives.
# No network, real installations or user data.
set -euo pipefail
src=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp/home with spaces" XDG_DATA_HOME="$tmp/data" PATH="$tmp/bin:$PATH"
export MAILCRAFT_NO_LAUNCH=1
export fixtures="$tmp/out"
mkdir -p "$fixtures" "$tmp/bin" "$tmp/app/bin"

cat > "$tmp/bin/curl" <<'STUB'
#!/bin/sh
file=''
url=''
prev=''
for arg in "$@"; do
  if [ "$prev" = -o ]; then file=$arg; fi
  case "$arg" in
    https://github.com/matvelloso/mailcraft/releases/download/*|https://api.github.com/repos/matvelloso/mailcraft/*)
      url=$arg
      ;;
  esac
  prev=$arg
done
case "$url" in
  */releases/latest)
    [ -f "$fixtures/latest.json" ] || exit 22
    cp "$fixtures/latest.json" "$file"
    ;;
  */releases\?*)
    cp "$fixtures/releases.json" "$file"
    ;;
  https://github.com/matvelloso/mailcraft/releases/download/*/*)
    rest=${url#https://github.com/matvelloso/mailcraft/releases/download/}
    tag=${rest%%/*}
    name=${rest#*/}
    if [ -f "$fixtures/$tag/$name" ]; then
      cp "$fixtures/$tag/$name" "$file"
    else
      cp "$fixtures/$name" "$file"
    fi
    ;;
  *)
    exit 22
    ;;
esac
STUB

# Force x86_64 Linux regardless of the test host.
cat > "$tmp/bin/uname" <<'STUB'
#!/bin/sh
if [ "$1" = -m ]; then echo x86_64; else echo Linux; fi
STUB
chmod +x "$tmp/bin/"*

sha() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum < "$1" | awk '{ print $1 }'
  else
    shasum -a 256 < "$1" | awk '{ print $1 }'
  fi
}

# 1. Test pinned release rendering, install, upgrade, tamper rejection, and rollback.
for tag in v1.0.0 v1.1.0; do
  printf '#!/bin/sh\n# %s\nexit 0\n' "$tag" > "$tmp/app/bin/mailcraft"
  printf '#!/bin/sh\n# cli %s\nexit 0\n' "$tag" > "$tmp/app/bin/mailcraft-cli"
  chmod +x "$tmp/app/bin/mailcraft" "$tmp/app/bin/mailcraft-cli"
  prefix="$fixtures/mailcraft-$tag"
  tar -czf "$prefix-linux-x64.tar.gz" -C "$tmp/app" .
  touch "$prefix-linux-arm64.tar.gz" "$prefix-macos-universal.zip" "$prefix-windows-x64.zip" "$prefix-windows-arm64.zip"
  mkdir -p "$fixtures/$tag"
  cp "$prefix-linux-x64.tar.gz" "$fixtures/$tag/"
  printf '%s  mailcraft-%s-linux-x64.tar.gz\n' "$(sha "$fixtures/$tag/mailcraft-$tag-linux-x64.tar.gz")" "$tag" > "$fixtures/$tag/SHA256SUMS.txt"
  bash "$src/render.sh" "$tag" "$fixtures" > "$tmp/notes"
  grep '^(' "$tmp/notes" > "$tmp/command"
  test -s "$tmp/command"
  sh "$tmp/command"
done

base="$HOME/.local/opt"
grep v1.1.0 "$base/mailcraft/bin/mailcraft"
grep v1.0.0 "$base/.mailcraft-previous/bin/mailcraft"
grep '^Exec=' "$XDG_DATA_HOME/applications/mailcraft-fork.desktop"
test -L "$HOME/.local/bin/mailcraft-cli"
echo tampered >> "$fixtures/install.sh"
if sh "$tmp/command"; then exit 1; fi
sh "$src/install.sh" rollback
grep v1.0.0 "$base/mailcraft/bin/mailcraft"
bash "$src/smoke.sh" "$prefix-linux-x64.tar.gz"

# 2. Test one-line latest-release installer (install-latest.sh):
#    - skips non-app model-* releases, defaults to stable channel (auto-update ON)
#    - upgrades cleanly and symlinks mailcraft-cli
#    - supports preview channel when only a preview release is newer
#    - rejects tampered archives via SHA256SUMS.txt and supports rollback.
rm -rf "$HOME/.local" "$XDG_DATA_HOME"
printf '{"tag_name":"v1.0.0"}\n' > "$fixtures/latest.json"
sh "$src/install-latest.sh"
grep v1.0.0 "$base/mailcraft/bin/mailcraft"
[[ $(cat "$base/.mailcraft-channel") = stable ]]
test -L "$HOME/.local/bin/mailcraft-cli"
grep 'cli v1.0.0' "$HOME/.local/bin/mailcraft-cli"

printf '{"tag_name":"v1.1.0"}\n' > "$fixtures/latest.json"
sh "$src/install-latest.sh"
grep v1.1.0 "$base/mailcraft/bin/mailcraft"
grep v1.0.0 "$base/.mailcraft-previous/bin/mailcraft"
[[ $(cat "$base/.mailcraft-channel") = stable ]]

# Preview fallback when /releases/latest is absent (404) and list begins with a model-* release.
rm -f "$fixtures/latest.json"
tag="v1.2.0-preview.1"
printf '#!/bin/sh\n# %s\nexit 0\n' "$tag" > "$tmp/app/bin/mailcraft"
printf '#!/bin/sh\n# cli %s\nexit 0\n' "$tag" > "$tmp/app/bin/mailcraft-cli"
chmod +x "$tmp/app/bin/mailcraft" "$tmp/app/bin/mailcraft-cli"
mkdir -p "$fixtures/$tag"
tar -czf "$fixtures/$tag/mailcraft-$tag-linux-x64.tar.gz" -C "$tmp/app" .
printf '%s  mailcraft-%s-linux-x64.tar.gz\n' "$(sha "$fixtures/$tag/mailcraft-$tag-linux-x64.tar.gz")" "$tag" > "$fixtures/$tag/SHA256SUMS.txt"
printf '[{"tag_name":"model-deadbeef"},{"tag_name":"%s"},{"tag_name":"v1.1.0"}]\n' "$tag" > "$fixtures/releases.json"
sh "$src/install-latest.sh"
grep "$tag" "$base/mailcraft/bin/mailcraft"
[[ $(cat "$base/.mailcraft-channel") = preview ]]

# Tampered archive must be rejected without losing the working installation.
echo corrupt >> "$fixtures/$tag/mailcraft-$tag-linux-x64.tar.gz"
if sh "$src/install-latest.sh" preview; then exit 1; fi
grep "$tag" "$base/mailcraft/bin/mailcraft"

# Rollback restores v1.1.0 and pins the channel.
sh "$src/install-latest.sh" rollback
grep v1.1.0 "$base/mailcraft/bin/mailcraft"
[[ $(cat "$base/.mailcraft-channel") = pinned ]]
