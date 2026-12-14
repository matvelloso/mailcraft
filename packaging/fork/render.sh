#!/usr/bin/env bash
# Run on the Linux publishing runner, with all five archives already staged.
set -euo pipefail
tag=$1
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-preview\.[0-9]+)?$ ]] || exit 1
dir=$2
src=$(cd "$(dirname "$0")" && pwd)
cd "$dir"
sha() { sha256sum "$1" | cut -d' ' -f1; }
replace=("-e" "s/@TAG@/$tag/g")
add() {
  local digest
  digest=$(sha "mailcraft-$tag-$2")
  replace+=("-e" "s/@$1@/$digest/g")
}
add MAC macos-universal.zip
add WINDOWS_X64 windows-x64.zip
add WINDOWS_ARM64 windows-arm64.zip
add LINUX_X64 linux-x64.tar.gz
add LINUX_ARM64 linux-arm64.tar.gz
sed "${replace[@]}" "$src/install.sh" >install.sh
sed "${replace[@]}" "$src/install.ps1" >install.ps1
base="https://github.com/matvelloso/mailcraft/releases/download/$tag"
cat <<EOF
# MailCraft $tag

Close MailCraft before switching versions. These commands install this exact release for your user.
The installer verifies each archive before unpacking. The optional multilingual model downloads separately.

## macOS or Linux

\`\`\`sh
(set -eu; f=\$(mktemp); trap 'rm -f "\$f"' EXIT; curl -qfsSL --proto '=https' '$base/install.sh' -o "\$f"; if command -v sha256sum >/dev/null; then h=\$(sha256sum < "\$f"); else h=\$(shasum -a 256 < "\$f"); fi; [ "\${h%% *}" = '$(sha install.sh)' ] || { echo "Installer checksum mismatch" >&2; exit 1; }; sh "\$f" pinned)
\`\`\`

## Windows PowerShell

\`\`\`powershell
& { \$ErrorActionPreference='Stop'; \$f=[IO.Path]::GetTempFileName(); try { Invoke-WebRequest -UseBasicParsing '$base/install.ps1' -OutFile \$f; if ((Get-FileHash -LiteralPath \$f -Algorithm SHA256).Hash -ne '$(sha install.ps1)') { throw 'Checksum mismatch' }; & ([scriptblock]::Create([IO.File]::ReadAllText(\$f))) pinned } finally { Remove-Item -LiteralPath \$f -Force } }
\`\`\`

To follow signed updates, replace the final \`pinned\` argument with \`preview\` (including stable releases) or, on a stable release, \`stable\`. Use \`rollback\` to restore the previous application and pin it. Mail data is separate.
EOF
