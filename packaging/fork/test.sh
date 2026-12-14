#!/usr/bin/env bash
# Exercise generated one-liners with synthetic archives. No network, real installations or data.
set -euo pipefail
src=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp/home with spaces" XDG_DATA_HOME="$tmp/data" PATH="$tmp/bin:$PATH"
export fixtures="$tmp/out"
mkdir -p "$fixtures" "$tmp/bin" "$tmp/app/bin"
cat > "$tmp/bin/curl" <<'STUB'
#!/bin/sh
for arg in "$@"; do
  if [ "${prev:-}" = -o ]; then file=$arg; fi
  case "$arg" in https://github.com/matvelloso/mailcraft/releases/download/*) url=$arg;; esac
  prev=$arg
done
cp "$fixtures/${url##*/}" "$file"
STUB
# Force x86_64 regardless of the test host.
printf '#!/bin/sh\nif [ "$1" = -m ]; then echo x86_64; else echo Linux; fi\n' >"$tmp/bin/uname"
chmod +x "$tmp/bin/"*
for tag in v1.0.0 v1.1.0; do
  printf '#!/bin/sh\n# %s\nexit 0\n' "$tag" > "$tmp/app/bin/mailcraft"
  chmod +x "$tmp/app/bin/mailcraft"
  prefix="$fixtures/mailcraft-$tag"
  tar -czf "$prefix-linux-x64.tar.gz" -C "$tmp/app" .
  touch "$prefix-linux-arm64.tar.gz" "$prefix-macos-universal.zip" "$prefix-windows-x64.zip" "$prefix-windows-arm64.zip"
  bash "$src/render.sh" "$tag" "$fixtures" > "$tmp/notes"
  grep '^(' "$tmp/notes" > "$tmp/command"
  test -s "$tmp/command"
  sh "$tmp/command"
done
base="$HOME/.local/opt"
grep v1.1.0 "$base/mailcraft/bin/mailcraft"
grep v1.0.0 "$base/.mailcraft-previous/bin/mailcraft"
grep '^Exec=' "$XDG_DATA_HOME/applications/mailcraft-fork.desktop"
echo tampered >> "$fixtures/install.sh"
if sh "$tmp/command"; then exit 1; fi
sh "$src/install.sh" rollback
grep v1.0.0 "$base/mailcraft/bin/mailcraft"
bash "$src/smoke.sh" "$prefix-linux-x64.tar.gz"
