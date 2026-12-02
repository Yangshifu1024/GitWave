param(
    [Parameter(Mandatory)][string] $Binary,
    [Parameter(Mandatory)][string] $OutputDirectory,
    [switch] $Stable
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows) {
    throw 'Build the NSIS installer on Windows.'
}

$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$executable = Get-Item -LiteralPath $Binary
if ($executable.Name -ne 'gitwave-gpui.exe') {
    throw 'Expected the built gitwave-gpui.exe.'
}
$version = (Get-Content -Raw (Join-Path $repo 'src-tauri/tauri.conf.json') | ConvertFrom-Json).version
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
    if ($Stable) {
        $name = 'gitwave'
        $productName = 'GitWave'
        $identifier = 'desktop.gitwave.work'
        $publisher = 'gitwave'
        $installerName = "GitWave_${version}_x64-setup.exe"
        $binaries = New-Item -ItemType Directory (Join-Path $work 'bin')
        $stableExecutable = Join-Path $binaries.FullName 'gitwave.exe'
        Copy-Item -LiteralPath $executable.FullName -Destination $stableExecutable
        $executable = Get-Item -LiteralPath $stableExecutable
    }

    $licenses = [ordered]@{
        'copyright' = 'LICENSE'
        'Roboto-Mono-OFL.txt' = 'src-gpui/assets/roboto-mono/OFL.txt'
        'CLDR-LICENSE.txt' = 'src-gpui/assets/history-dates/LICENSE'
        'libgit2-COPYING.txt' = 'src-tauri/vendor/libgit2-sys/libgit2/COPYING'
        'libgit2-APACHE.txt' = 'src-tauri/vendor/libgit2-sys/LICENSE-APACHE'
        'libgit2-MIT.txt' = 'src-tauri/vendor/libgit2-sys/LICENSE-MIT'
        'llhttp-MIT.txt' = 'src-tauri/vendor/libgit2-sys/libgit2/deps/llhttp/LICENSE-MIT'
    }
    $resources = @(
        foreach ($license in $licenses.GetEnumerator()) {
            @{ src = (Join-Path $repo $license.Value); target = "licenses/$($license.Key)" }
        }
        foreach ($license in Get-ChildItem -LiteralPath (Join-Path $PSScriptRoot 'licenses') -Filter '*.txt') {
            @{ src = $license.FullName; target = "licenses/$($license.Name)" }
        }
    )
    $icon = Join-Path $repo 'src-tauri/icons/icon.ico'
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
        resources = $resources
        windows = @{ allowDowngrades = $true }
        nsis = @{ installMode = 'currentUser'; installerIcon = $icon }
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
