param(
    [ValidateSet('auto','stable','preview','pinned','rollback')][string]$Channel = 'auto',
    [string]$Version = ''
)
$ErrorActionPreference = 'Stop'

if ($Channel -eq 'auto' -and $env:MAILCRAFT_CHANNEL) {
    if ($env:MAILCRAFT_CHANNEL -notin @('auto', 'stable', 'preview', 'pinned', 'rollback')) {
        throw "Invalid MAILCRAFT_CHANNEL: $($env:MAILCRAFT_CHANNEL)"
    }
    $Channel = $env:MAILCRAFT_CHANNEL
}
if (-not $Version -and $env:MAILCRAFT_VERSION) {
    $Version = $env:MAILCRAFT_VERSION
}

$repo = 'matvelloso/mailcraft'
$api = "https://api.github.com/repos/$repo"
$dlBase = "https://github.com/$repo/releases/download"
$headers = @{
    'Accept'     = 'application/vnd.github+json'
    'User-Agent' = 'MailCraft-Installer'
}

$cpu = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
switch ($cpu) {
    'AMD64' { $arch = 'x64' }
    'ARM64' { $arch = 'arm64' }
    default { throw "Unsupported CPU $cpu" }
}

$base = Join-Path $env:LOCALAPPDATA 'Programs'
$app = Join-Path $base 'MailCraft'
$marker = Join-Path $base '.mailcraft-channel'
$backup = Join-Path $base '.mailcraft-previous'
$stage = Join-Path $base ('.mailcraft-stage-' + [guid]::NewGuid())
[IO.Directory]::CreateDirectory($base) | Out-Null
$lock = [IO.File]::Open((Join-Path $base '.mailcraft-installing'), 'OpenOrCreate', 'ReadWrite', 'None')

function Test-ReleaseTag {
    param([string]$Candidate)
    return ($Candidate -match '^v\d+\.\d+\.\d+(-[A-Za-z0-9.]+)?$')
}

function Resolve-ReleaseTag {
    param([string]$RequestedChannel)
    if ($RequestedChannel -ne 'preview') {
        try {
            $latest = Invoke-RestMethod -UseBasicParsing -Headers $headers -Uri "$api/releases/latest"
            if ($latest -and $latest.tag_name -and (Test-ReleaseTag $latest.tag_name) -and (-not $latest.tag_name.Contains('-'))) {
                return [string]$latest.tag_name
            }
        } catch {
            if ($RequestedChannel -eq 'stable') {
                throw "No stable release published yet in $repo (try setting MAILCRAFT_CHANNEL=preview)"
            }
        }
    }
    $list = Invoke-RestMethod -UseBasicParsing -Headers $headers -Uri "$api/releases?per_page=30"
    foreach ($rel in $list) {
        if ($rel.draft) { continue }
        $t = [string]$rel.tag_name
        if (-not (Test-ReleaseTag $t)) { continue }
        if ($RequestedChannel -eq 'stable' -and $t.Contains('-')) { continue }
        return $t
    }
    throw "No MailCraft release found in $repo"
}

try {
    if (((Test-Path -LiteralPath $app) -or (Test-Path -LiteralPath $backup)) -and -not (Test-Path -LiteralPath $marker)) {
        throw "Move the unmanaged installation at $app aside first"
    }
    [IO.Directory]::CreateDirectory($stage) | Out-Null

    if ($Channel -eq 'rollback') {
        if (-not (Test-Path -LiteralPath $backup) -or -not (Test-Path -LiteralPath $marker)) {
            throw 'No previous installation'
        }
        $next = $backup
        $resolvedChannel = 'pinned'
    } else {
        if ($Version) {
            if (-not (Test-ReleaseTag $Version)) { throw "Invalid release tag: $Version" }
            $tag = $Version
            $resolvedChannel = if ($Channel -eq 'auto') { 'pinned' } else { $Channel }
        } else {
            $tag = Resolve-ReleaseTag -RequestedChannel $Channel
            if ($Channel -eq 'auto') {
                $resolvedChannel = if ($tag.Contains('-')) { 'preview' } else { 'stable' }
            } else {
                $resolvedChannel = $Channel
            }
        }
        if ($resolvedChannel -eq 'stable' -and $tag.Contains('-')) {
            throw 'A preview release cannot start the stable channel'
        }

        $asset = "mailcraft-$tag-windows-$arch.zip"
        $sumsFile = Join-Path $stage 'SHA256SUMS.txt'
        $file = Join-Path $stage $asset
        Write-Output "Installing MailCraft $tag ($asset)..."
        Invoke-WebRequest -UseBasicParsing -Headers $headers -Uri "$dlBase/$tag/SHA256SUMS.txt" -OutFile $sumsFile

        $matched = @()
        foreach ($line in (Get-Content -LiteralPath $sumsFile)) {
            if ($line -match '^\s*([0-9a-fA-F]{64})\s+\*?(.+?)\s*$') {
                if ($Matches[2] -eq $asset) {
                    $matched += $Matches[1].ToLowerInvariant()
                }
            }
        }
        $unique = @($matched | Select-Object -Unique)
        if ($unique.Count -ne 1) {
            throw "SHA256SUMS.txt for $tag does not contain a unique checksum for $asset"
        }
        $digest = $unique[0]

        Invoke-WebRequest -UseBasicParsing -Headers $headers -Uri "$dlBase/$tag/$asset" -OutFile $file
        $actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actual -ne $digest) {
            throw 'Checksum mismatch'
        }

        $next = Join-Path $stage 'next'
        Expand-Archive -LiteralPath $file -DestinationPath $next
        if (-not (Test-Path -LiteralPath (Join-Path $next 'mailcraft.exe') -PathType Leaf)) {
            throw 'Missing executable'
        }
    }

    Set-Content -LiteralPath $marker -Value pinned -Encoding ASCII
    $old = Join-Path $stage 'old'
    if (Test-Path -LiteralPath $app) { [IO.Directory]::Move($app, $old) }
    try { [IO.Directory]::Move($next, $app) }
    catch {
        if (Test-Path -LiteralPath $old) { [IO.Directory]::Move($old, $app) }
        throw
    }
    if (Test-Path -LiteralPath $old) {
        if (Test-Path -LiteralPath $backup) { [IO.Directory]::Move($backup, (Join-Path $stage 'expired')) }
        [IO.Directory]::Move($old, $backup)
    }
    Set-Content -LiteralPath $marker -Value $resolvedChannel -Encoding ASCII

    $exe = Join-Path $app 'mailcraft.exe'
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'MailCraft.lnk'))
    $shortcut.TargetPath = $exe
    $shortcut.Save()

    Write-Output "MailCraft installed in $app (channel: $resolvedChannel)"
    if ($resolvedChannel -eq 'stable' -or $resolvedChannel -eq 'preview') {
        Write-Output "Automatic updates are enabled ($resolvedChannel channel from $repo)."
    }
    $cli = Join-Path $app 'mailcraft-cli.exe'
    if (Test-Path -LiteralPath $cli -PathType Leaf) {
        Write-Output "CLI available at: $cli"
    }
    if ($env:MAILCRAFT_NO_LAUNCH -ne '1') {
        Start-Process -FilePath $exe
    }
} finally {
    $lock.Dispose()
    if ((Test-Path -LiteralPath $stage) -and -not (Test-Path -LiteralPath (Join-Path $stage 'old'))) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
