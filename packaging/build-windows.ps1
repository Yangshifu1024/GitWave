param(
    [Parameter(Mandatory)][string] $Binary,
    [Parameter(Mandatory)][string] $OutputDirectory,
    [switch] $Stable
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows) {
    throw 'Build the NSIS installer on Windows.'
}

$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$executable = Get-Item -LiteralPath $Binary
if ($executable.Name -ne 'gitwave.exe') {
    throw 'Expected the built gitwave.exe.'
}
$version = (Get-Content -Raw (Join-Path $repo 'release.json') | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+$') {
    throw 'Expected a three-component GitWave release version.'
}

$output = (New-Item -ItemType Directory -Force $OutputDirectory).FullName
$work = Join-Path ([IO.Path]::GetTempPath()) ('gitwave-packager-' + [guid]::NewGuid())
New-Item -ItemType Directory $work | Out-Null
try {
    $name = 'gitwave-gpui-preview'
    $productName = 'GitWave GPUI Preview'
    $identifier = 'desktop.gitwave.work.gpui-preview'
    $publisher = 'GitWave'
    $installerName = "GitWave-GPUI-Preview-$version-windows-x64-setup.exe"
    $installedExecutable = 'gitwave-gpui.exe'
    if ($Stable) {
        $name = 'gitwave'
        $productName = 'GitWave'
        $identifier = 'desktop.gitwave.work'
        $publisher = 'gitwave'
        $installerName = "GitWave_${version}_x64-setup.exe"
        $installedExecutable = 'gitwave.exe'
    }
    $binaries = New-Item -ItemType Directory (Join-Path $work 'bin')
    $stagedExecutable = Join-Path $binaries.FullName $installedExecutable
    Copy-Item -LiteralPath $executable.FullName -Destination $stagedExecutable
    $executable = Get-Item -LiteralPath $stagedExecutable

    $notices = Join-Path $PSScriptRoot 'LICENSES.txt'
    $cleanupLegacyNotices = @'
Section -RemoveLegacyNotices
  IfFileExists "$INSTDIR\licenses\*.*" 0 cleanup_done
  SetOutPath "$INSTDIR"
  ClearErrors
  File /oname=LICENSES.txt "{0}"
  IfErrors cleanup_done
  Delete "$INSTDIR\licenses\copyright"
  Delete "$INSTDIR\licenses\CLDR-LICENSE.txt"
  Delete "$INSTDIR\licenses\GPUI-fast-APACHE.txt"
  Delete "$INSTDIR\licenses\GPUI-Kit-LUCIDE.txt"
  Delete "$INSTDIR\licenses\libgit2-APACHE.txt"
  Delete "$INSTDIR\licenses\libgit2-COPYING.txt"
  Delete "$INSTDIR\licenses\libgit2-MIT.txt"
  Delete "$INSTDIR\licenses\llhttp-MIT.txt"
  Delete "$INSTDIR\licenses\Roboto-Mono-OFL.txt"
  RMDir "$INSTDIR\licenses"
cleanup_done:
  ClearErrors
SectionEnd
'@ -f $notices

    $icon = Join-Path $repo 'assets/icons/icon.ico'
    $config = @{
        name = $name
        productName = $productName
        version = $version
        identifier = $identifier
        publisher = $publisher
        formats = @('nsis')
        targetTriple = 'x86_64-pc-windows-msvc'
        outDir = $work
        binariesDir = $executable.DirectoryName
        binaries = @(@{ path = $executable.BaseName; main = $true })
        icons = @($icon)
        resources = @(@{ src = $notices; target = 'LICENSES.txt' })
        windows = @{ allowDowngrades = $true }
        nsis = @{
            installMode = 'currentUser'
            installerIcon = $icon
            preinstallSection = $cleanupLegacyNotices
        }
    }
    $configPath = Join-Path $work 'packager.json'
    [IO.File]::WriteAllText($configPath, ($config | ConvertTo-Json -Depth 6))
    cargo packager --config $configPath
    if ($LASTEXITCODE -ne 0) { throw "cargo-packager exited with $LASTEXITCODE" }

    $installers = @(Get-ChildItem -LiteralPath $work -Filter '*.exe' -File)
    if ($installers.Count -ne 1) { throw 'Expected exactly one NSIS installer.' }
    $destination = Join-Path $output $installerName
    Move-Item -Force -LiteralPath $installers[0].FullName -Destination $destination
    Write-Output $destination
} finally {
    Remove-Item -Recurse -Force -LiteralPath $work
}
