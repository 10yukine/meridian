#Requires -Version 7.4
# Builds Meridian for Windows and zips it: target\meridian-windows-x64.zip (unzip, double-click Meridian.exe).
# Without -Release this is a dev build: offline accounts and the game download are allowed.
# With -From nothing is compiled: a ready folder, both Minecraft versions, is checked and zipped.
[CmdletBinding(DefaultParameterSetName = 'Build')]
param(
    [Parameter(ParameterSetName = 'Build')]
    [ValidateSet('release', 'fast')]
    [string]$Profile = 'release',
    [Parameter(ParameterSetName = 'Build')]
    [switch]$Release,
    # A folder where the game's files were imported once (it has .local\minecraft, research-lock.json):
    # the exporters are compiled there. Default: this checkout.
    [Parameter(ParameterSetName = 'Build')]
    [string]$PrepareRoot,
    # The programs and their files as they unzip, without the licences and README.txt.
    [Parameter(ParameterSetName = 'From', Mandatory)]
    [string]$From,
    # The ZIP to write. Default: target\meridian-windows-x64.zip.
    [string]$Out
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$cargoOutput = if ($env:CARGO_TARGET_DIR) {
    [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR, $root)
} else {
    Join-Path $root 'target'
}
$prepareRoot = if ($PrepareRoot) { (Resolve-Path -LiteralPath $PrepareRoot).Path } else { $root }
$name = 'meridian-windows-x64'
$folder = Join-Path $cargoOutput $name
$zip = if ($Out) { [IO.Path]::GetFullPath($Out, $PWD.ProviderPath) } else { Join-Path $cargoOutput "$name.zip" }

# What the launcher's updater takes (package_path and extract in
# crates/meridian-launcher/src/update/desktop.rs). Case matters there, so it does here.
function Assert-Package([string]$Folder) {
    $engine = 'engines/[0-9]+(\.[0-9]+)*'
    $file = '(Meridian\.exe|horizon-wasm-std\.wasm|builtin-mods/[A-Za-z0-9_-]+\.hmod|exporters/(manifest\.json|(server|client)(\.log|/dev/horizonlab/parity/[A-Za-z0-9_$]+\.class)))'
    $directory = '(builtin-mods|exporters(/(server|client)(/dev(/horizonlab(/parity)?)?)?)?)'
    $found = [Collections.Generic.HashSet[string]]::new()
    $programs = @('')
    foreach ($item in Get-ChildItem -LiteralPath $Folder -Recurse -Force) {
        $path = [IO.Path]::GetRelativePath($Folder, $item.FullName).Replace('\', '/')
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "A link: $path" }
        if ($item.PSIsContainer) {
            if ($path -cnotmatch "^(engines|$engine|($engine/)?$directory)`$") { throw "Not part of a Meridian package: $path" }
            if ($path -cmatch "^$engine`$") { $programs += "$path/" }
        } else {
            if ($path -cnotmatch "^($engine/)?$file`$") { throw "Not part of a Meridian package: $path" }
            if (!$item.Length -and $path -cnotmatch '\.log$') { throw "Empty file: $path" }
            $null = $found.Add($path)
        }
    }
    $required = @('exporters/client/dev/horizonlab/parity/PrepareWorker.class',
        'exporters/server/dev/horizonlab/parity/PrepareWorker.class')
    foreach ($program in $programs) {
        $required += "${program}Meridian.exe", "${program}horizon-wasm-std.wasm", "${program}exporters/manifest.json"
    }
    foreach ($path in $required) {
        if (!$found.Contains($path)) { throw "Missing from the package: $path" }
    }
}

# $Source's files with the licences and the player's README beside them.
function Write-Zip([string]$Source) {
    $readme = @'
Meridian for Windows

1. Unzip this folder anywhere.
2. Double-click Meridian.exe.
3. Sign in with a Microsoft account that owns Minecraft: Java Edition, choose a profile, then press Play.

Your worlds, profiles and settings are kept in %APPDATA%\Meridian.
Updating by hand: close Meridian, then unzip the new version over this folder.
Windows may warn you the first time, because Meridian isn't signed yet: choose More info, then Run anyway.
To remove Meridian, delete this folder. Deleting %APPDATA%\Meridian as well also deletes your worlds.
Meridian is built on Horizon. Licences and credits: LICENSE and THIRD_PARTY_NOTICES.md.
'@
    $entries = [ordered]@{}
    foreach ($item in Get-ChildItem -LiteralPath $Source -Recurse -File -Force) {
        $entries[[IO.Path]::GetRelativePath($Source, $item.FullName).Replace('\', '/')] = $item.FullName
    }
    foreach ($document in 'LICENSE', 'THIRD_PARTY_NOTICES.md') { $entries[$document] = Join-Path $root $document }

    New-Item -ItemType Directory -Force -Path (Split-Path $zip) | Out-Null
    if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
    # .NET rather than Compress-Archive, which struggles with programs this large.
    $archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($entry in $entries.GetEnumerator()) {
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $entry.Value, $entry.Key) | Out-Null
        }
        $writer = [IO.StreamWriter]::new($archive.CreateEntry('README.txt').Open())
        try { $writer.WriteLine($readme) } finally { $writer.Dispose() }
    } finally {
        $archive.Dispose()
    }
    # The updater's MAX_ARCHIVE and MAX_EXTRACTED.
    $unpacked = ($entries.Values | Get-Item | Measure-Object -Sum Length).Sum
    if ((Get-Item -LiteralPath $zip).Length -gt 512MB -or $unpacked -gt 1GB) {
        Remove-Item -LiteralPath $zip -Force
        throw 'The package is too large for the launcher to update to.'
    }
    Write-Host "Built $zip"
}

if ($From) {
    $source = (Resolve-Path -LiteralPath $From).ProviderPath
    Assert-Package $source
    Write-Zip $source
    return
}

$previousClientId = $env:HORIZON_MSA_CLIENT_ID
$previousRelease = $env:MERIDIAN_RELEASE
Push-Location -LiteralPath $root
try {
    # Release builds follow Minecraft's EULA (meridian-launcher RELEASE); dev builds stay open.
    $env:MERIDIAN_RELEASE = if ($Release) { '1' } else { $null }
    # The same Microsoft sign-in application as the APK (Build-Apk.ps1).
    if ($null -eq $previousClientId) {
        $env:HORIZON_MSA_CLIENT_ID = 'a3834636-8758-4bc7-9767-35c8ccc9d45d'
    } elseif ([string]::IsNullOrWhiteSpace($previousClientId)) {
        Write-Warning 'Microsoft sign-in disabled.'
    }
    if ($Release -and [string]::IsNullOrWhiteSpace($env:HORIZON_MSA_CLIENT_ID)) {
        throw 'A release build needs HORIZON_MSA_CLIENT_ID: players sign in with Microsoft.'
    }

    # The shared support file every WebAssembly mod needs, beside the executable (the game looks
    # for it there). It is built with the same tree, so it matches the game.
    cargo build --locked -p cargo-horizon-mod --target-dir $cargoOutput -j 2
    $wasmStd = Join-Path $cargoOutput 'horizon-wasm-std.wasm'
    & (Join-Path $cargoOutput 'debug/cargo-horizon-mod.exe') wasm-std $wasmStd

    # The built-in mods, built as for the APK (Build-Apk.ps1). They go beside the executable.
    $mods = foreach ($mod in @{ 'logical-zoom' = 'logical_zoom'; 'bedrock-hud' = 'meridian_bedrock_hud' }.GetEnumerator()) {
        $modDir = Join-Path $root "mods/$($mod.Key)"
        $manifest = Join-Path $modDir 'horizon-mod.toml'
        $manifestBackup = [IO.File]::ReadAllBytes($manifest)
        Push-Location -LiteralPath $modDir
        try {
            & (Join-Path $cargoOutput 'debug/cargo-horizon-mod.exe') build --wasm | Out-Host
        } finally {
            Pop-Location
            [IO.File]::WriteAllBytes($manifest, $manifestBackup)
            Remove-Item -LiteralPath (Join-Path $modDir 'mod.wasm') -Force -ErrorAction Ignore
        }
        Join-Path $modDir "target/horizon-mod/$($mod.Value).hmod"
    }

    # The exporters (Java classes that read Minecraft's data), compiled once here: a player's PC
    # has Mojang's runtime, which has no compiler. They go beside the executable.
    $exporters = $null
    try {
        cargo build --locked -p horizon-prepare --target-dir $cargoOutput -j 2
        $out = & (Join-Path $cargoOutput 'debug/horizon-prepare.exe') compile-exporters --root $prepareRoot
        $exporters = ($out | Select-Object -Last 1).Trim()
        if (!(Test-Path -LiteralPath (Join-Path $exporters 'manifest.json') -PathType Leaf)) {
            throw "Missing exporters manifest in $exporters"
        }
    } catch {
        if ($Release) { throw }
        Write-Warning "Precompiled exporters skipped (installing needs a JDK on the player's PC): $($_.Exception.Message)"
        $exporters = $null
    }

    cargo build --locked -p horizon-game --bin meridian --profile $Profile --target-dir $cargoOutput -j 2
} finally {
    $env:HORIZON_MSA_CLIENT_ID = $previousClientId
    $env:MERIDIAN_RELEASE = $previousRelease
    Pop-Location
}

if (Test-Path -LiteralPath $folder) { Remove-Item -LiteralPath $folder -Recurse -Force }
New-Item -ItemType Directory -Path $folder | Out-Null
Copy-Item -LiteralPath (Join-Path $cargoOutput "$Profile/meridian.exe") -Destination (Join-Path $folder 'Meridian.exe')
Copy-Item -LiteralPath $wasmStd -Destination $folder
New-Item -ItemType Directory -Path (Join-Path $folder 'builtin-mods') | Out-Null
Copy-Item -LiteralPath $mods -Destination (Join-Path $folder 'builtin-mods')
if ($exporters) { Copy-Item -LiteralPath $exporters -Destination (Join-Path $folder 'exporters') -Recurse }
Write-Zip $folder
