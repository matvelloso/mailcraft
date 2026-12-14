#!/usr/bin/env bash
set -euo pipefail
src=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp/user with spaces" XDG_DATA_HOME="$tmp/desktop"
file=$1
if command -v sha256sum >/dev/null; then sum=$(sha256sum < "$file"); else sum=$(shasum -a 256 < "$file"); fi
case $(uname -s) in
  Linux) base="$HOME/.local/opt"; app="$base/mailcraft";;
  Darwin) base="$HOME/Applications"; app="$base/MailCraft.app";;
  *) exit 1;;
esac
sh "$src/install.sh" pinned "$file" "${sum%% *}"
[[ -d $app && $(cat "$base/.mailcraft-channel") = pinned ]]
if sh "$src/install.sh" stable "$file" bad; then exit 1; fi
[[ $(cat "$base/.mailcraft-channel") = pinned ]]
sh "$src/install.sh" preview "$file" "${sum%% *}"
[[ -d $base/.mailcraft-previous && $(cat "$base/.mailcraft-channel") = preview ]]
sh "$src/install.sh" rollback "$file" unused
[[ -d $app && $(cat "$base/.mailcraft-channel") = pinned ]]
