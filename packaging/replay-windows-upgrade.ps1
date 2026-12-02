param(
    [Parameter(Mandatory)][string] $BaselineInstaller,
    [Parameter(Mandatory)][string] $Binary,
    [Parameter(Mandatory)][string] $FixtureDirectory,
    [switch] $Stable
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$configPath = Join-Path $repo 'release.json'
$original = [IO.File]::ReadAllBytes($configPath)
$config = [Text.Encoding]::UTF8.GetString($original) | ConvertFrom-Json
$baselineVersion = [version]$config.version
$upgradeVersion = "$($baselineVersion.Major).$($baselineVersion.Minor).$($baselineVersion.Build + 1)"
$first = (Get-Item -LiteralPath $BaselineInstaller).FullName
$binaryHash = (Get-FileHash -LiteralPath $Binary).Hash
$baselineHash = (Get-FileHash -LiteralPath $first).Hash
$bundleArgs = @()
if ($Stable) { $bundleArgs = @('--features', 'stable-bundle') }

try {
    $config.version = $upgradeVersion
    [IO.File]::WriteAllText($configPath, ($config | ConvertTo-Json -Depth 32))
    cargo build --release --locked --manifest-path (Join-Path $repo 'Cargo.toml') `
        --target x86_64-pc-windows-msvc @bundleArgs
    if ($LASTEXITCODE -ne 0) { throw 'The upgrade fixture could not be built' }
    $updatedBinaryHash = (Get-FileHash -LiteralPath $Binary).Hash
    if ($updatedBinaryHash -eq $binaryHash) { throw 'The two binaries must differ' }
    & (Join-Path $PSScriptRoot 'build-windows.ps1') -Binary $Binary -OutputDirectory $FixtureDirectory -Stable:$Stable
} finally {
    [IO.File]::WriteAllBytes($configPath, $original)
}

$installerName = if ($Stable) {
    "GitWave_${upgradeVersion}_x64-setup.exe"
} else {
    "GitWave-GPUI-Preview-$upgradeVersion-windows-x64-setup.exe"
}
$second = Join-Path $FixtureDirectory $installerName
if ((Get-FileHash -LiteralPath $second).Hash -eq $baselineHash) {
    throw 'The two NSIS installers must differ'
}

$previewDatabase = Join-Path $env:LOCALAPPDATA 'GitWave-GPUI-Preview\state.db'
$stableDatabase = Join-Path $env:APPDATA 'GitWave\state.db'
$appName, $executable, $database, $otherDatabase = if ($Stable) {
    'GitWave', 'gitwave.exe', $stableDatabase, $previewDatabase
} else {
    'GitWave GPUI Preview', 'gitwave-gpui.exe', $previewDatabase, $stableDatabase
}
$installDirectory = Join-Path $env:LOCALAPPDATA $appName
$installedBinary = Join-Path $installDirectory $executable
$uninstaller = Join-Path $installDirectory 'uninstall.exe'
$registration = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$appName"
if (-not (Test-Path $database -PathType Leaf) -or (Test-Path $registration) -or (Test-Path $otherDatabase)) {
    throw 'Expected the isolated profile left by the installation smoke test'
}

$checkProfile = @'
import sqlite3
import sys
from pathlib import Path

database = Path(sys.argv[1]).as_uri() + "?mode=rw"
workspace = ("0f936352-14c7-4c30-a9d3-02ec2dbe83bc", "NSIS upgrade replay")
with sqlite3.connect(database, uri=True) as db:
    if sys.argv[2] == "seed":
        db.execute(
            "INSERT INTO workspaces (id, name, settings_json, created_at, updated_at) VALUES (?, ?, ?, 1, 1)",
            (*workspace, '{"prompt_templates":{}}'),
        )
    assert db.execute("SELECT name FROM workspaces WHERE id=?", workspace[:1]).fetchone() == workspace[1:]
    assert db.execute("PRAGMA quick_check").fetchone() == ("ok",)
'@

function Confirm-Profile([string] $Mode = 'check') {
    $checkProfile | python - $database $Mode
    if ($LASTEXITCODE -ne 0) { throw 'The workspace or SQLite integrity check failed' }
    if (Test-Path $otherDatabase) { throw 'The other database was created during the replay' }
}

function Install-Candidate([string] $Installer, [string] $Version, [string] $ExpectedHash) {
    $process = Start-Process -FilePath $Installer -ArgumentList '/S' -PassThru -Wait
    if ($process.ExitCode -ne 0) { throw "NSIS installation of $Version failed: $($process.ExitCode)" }
    if ((Get-ItemProperty $registration).DisplayVersion -ne $Version) { throw "Expected installed version $Version" }
    if ((Get-FileHash -LiteralPath $installedBinary).Hash -ne $ExpectedHash) { throw "Unexpected binary for version $Version" }
    $app = Start-Process -FilePath $installedBinary -PassThru
    try {
        $deadline = [DateTime]::UtcNow.AddSeconds(30)
        do {
            $app.Refresh()
            if ($app.HasExited) { throw "GitWave $Version exited during startup: $($app.ExitCode)" }
            if ($app.MainWindowHandle -ne [IntPtr]::Zero) { break }
            Start-Sleep -Milliseconds 250
        } while ([DateTime]::UtcNow -lt $deadline)
        if ($app.MainWindowHandle -eq [IntPtr]::Zero) { throw "GitWave $Version did not open a window" }
        Confirm-Profile
    } finally {
        if (-not $app.HasExited) { Stop-Process -Id $app.Id; $app.WaitForExit() }
    }
    Write-Output "Launched $Version, matched its binary SHA-256 $ExpectedHash, and retained the workspace."
}

Confirm-Profile -Mode seed
try {
    Install-Candidate -Installer $first -Version ($baselineVersion.ToString()) -ExpectedHash $binaryHash
    $legacyNotices = New-Item -ItemType Directory -Path (Join-Path $installDirectory 'licenses')
    $legacyNotice = Join-Path $legacyNotices.FullName 'copyright'
    Copy-Item -LiteralPath (Join-Path $repo 'LICENSE') -Destination $legacyNotice
    Install-Candidate -Installer (Get-Item -LiteralPath $second).FullName -Version $upgradeVersion -ExpectedHash $updatedBinaryHash
    if (Test-Path $legacyNotices.FullName) { throw 'Upgrade left the legacy license directory' }
    $notices = Join-Path $installDirectory 'LICENSES.txt'
    if ((Get-FileHash $notices).Hash -ne (Get-FileHash (Join-Path $PSScriptRoot 'LICENSES.txt')).Hash) {
        throw 'Upgrade installed different license notices'
    }
    New-Item -ItemType Directory -Path $legacyNotices.FullName | Out-Null
    Copy-Item -LiteralPath (Join-Path $repo 'LICENSE') -Destination $legacyNotice
    $userFile = Join-Path $legacyNotices.FullName 'notes.txt'
    Set-Content -LiteralPath $userFile -Value 'User-owned file'
    Install-Candidate -Installer $first -Version ($baselineVersion.ToString()) -ExpectedHash $binaryHash
    if ((Test-Path $legacyNotice) -or (Get-Content -LiteralPath $userFile) -ne 'User-owned file') {
        throw 'Rollback did not preserve the user-owned file while removing the legacy notice'
    }
    Remove-Item -LiteralPath $userFile
    Remove-Item -LiteralPath $legacyNotices.FullName
} finally {
    if (Test-Path $uninstaller -PathType Leaf) {
        $process = Start-Process -FilePath $uninstaller -ArgumentList '/S' -PassThru -Wait
        if ($process.ExitCode -ne 0) { throw "NSIS cleanup failed: $($process.ExitCode)" }
    }
}
if ((Test-Path $installedBinary) -or (Test-Path $registration)) { throw 'NSIS cleanup left installed components' }
Confirm-Profile
