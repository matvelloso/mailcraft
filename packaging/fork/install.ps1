param(
    [ValidateSet('pinned','stable','preview','rollback')][string]$Channel = 'pinned',
    [string]$Archive, [string]$Expected
)
$ErrorActionPreference = 'Stop'
$tag = '@TAG@'
$cpu = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
switch ($cpu) {
    'AMD64' { $asset = "mailcraft-$tag-windows-x64.zip"; $digest = '@WINDOWS_X64@' }
    'ARM64' { $asset = "mailcraft-$tag-windows-arm64.zip"; $digest = '@WINDOWS_ARM64@' }
    default { throw "Unsupported CPU $cpu" }
}
$base = Join-Path $env:LOCALAPPDATA 'Programs'
$app = Join-Path $base 'MailCraft'
$marker = Join-Path $base '.mailcraft-channel'
$backup = Join-Path $base '.mailcraft-previous'
$stage = Join-Path $base ('.mailcraft-stage-' + [guid]::NewGuid())
[IO.Directory]::CreateDirectory($base) | Out-Null
$lock = [IO.File]::Open((Join-Path $base '.mailcraft-installing'),'OpenOrCreate','ReadWrite','None')
try {
    if (((Test-Path -LiteralPath $app) -or (Test-Path -LiteralPath $backup)) -and !(Test-Path -LiteralPath $marker)) { throw "Move the unmanaged installation at $app aside first" }
    [IO.Directory]::CreateDirectory($stage) | Out-Null
    if ($Channel -eq 'rollback') {
        if (!(Test-Path -LiteralPath $backup) -or !(Test-Path -LiteralPath $marker)) { throw 'No previous installation' }
        $next = $backup
        $Channel = 'pinned'
    } else {
        if ($Channel -eq 'stable' -and $tag.Contains('-')) { throw 'A preview cannot start the stable channel' }
        $file = Join-Path $stage $asset
        if ($Archive) {
            Copy-Item -LiteralPath $Archive -Destination $file
            $digest = $Expected
        } else {
            Invoke-WebRequest -UseBasicParsing -Uri "https://github.com/matvelloso/mailcraft/releases/download/$tag/$asset" -OutFile $file
        }
        if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $digest) { throw 'Checksum mismatch' }
        $next = Join-Path $stage 'next'
        Expand-Archive -LiteralPath $file -DestinationPath $next
        if (!(Test-Path -LiteralPath (Join-Path $next 'mailcraft.exe') -PathType Leaf)) { throw 'Missing executable' }
    }
    Set-Content -LiteralPath $marker -Value pinned -Encoding ASCII
    $old = Join-Path $stage 'old'
    if (Test-Path -LiteralPath $app) { [IO.Directory]::Move($app,$old) }
    try { [IO.Directory]::Move($next,$app) }
    catch {
        if (Test-Path -LiteralPath $old) { [IO.Directory]::Move($old,$app) }
        throw
    }
    if (Test-Path -LiteralPath $old) {
        if (Test-Path -LiteralPath $backup) { [IO.Directory]::Move($backup,(Join-Path $stage 'expired')) }
        [IO.Directory]::Move($old,$backup)
    }
    Set-Content -LiteralPath $marker -Value $Channel -Encoding ASCII
    $exe = Join-Path $app 'mailcraft.exe'
    if (!$Archive) {
        $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'MailCraft.lnk'))
        $shortcut.TargetPath = $exe
        $shortcut.Save()
        Start-Process -FilePath $exe
    }
} finally {
    $lock.Dispose()
    if ((Test-Path -LiteralPath $stage) -and !(Test-Path -LiteralPath (Join-Path $stage old))) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
