param([string]$Archive)
$ErrorActionPreference = 'Stop'
$previous = $env:LOCALAPPDATA
$dir = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
try {
    $env:LOCALAPPDATA = $dir
    $file = (Resolve-Path -LiteralPath $Archive).Path
    $hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
    $install = Join-Path $PSScriptRoot 'install.ps1'
    & $install pinned $file $hash
    $marker = Join-Path $dir 'Programs/.mailcraft-channel'
    if ((Get-Content $marker) -ne 'pinned') { throw 'Missing pin' }
    try { & $install stable $file 'bad'; throw 'Corrupt archive accepted' }
    catch { if ($_.Exception.Message -ne 'Checksum mismatch') { throw } }
    & $install preview $file $hash
    if ((Get-Content $marker) -ne 'preview') { throw 'Missing preview' }
    & $install rollback $file $hash
    if ((Get-Content $marker) -ne 'pinned') { throw 'Rollback did not pin' }
} finally {
    $env:LOCALAPPDATA = $previous
    if (Test-Path $dir) { Remove-Item -Recurse -Force -LiteralPath $dir }
}
