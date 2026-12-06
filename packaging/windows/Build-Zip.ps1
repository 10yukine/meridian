#Requires -Version 7.4
# Builds Meridian for Windows and zips it: target\meridian-windows-x64.zip (unzip, double-click Meridian.exe).
# Without -Release this is a dev build: offline accounts and the game download are allowed.
[CmdletBinding()]
param(
    [ValidateSet('release', 'fast')]
    [string]$Profile = 'release',
    [switch]$Release,
    # A folder where the game's files were imported once (it has .local\minecraft, research-lock.json):
    # the exporters are compiled there. Default: this checkout.
    [string]$PrepareRoot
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
$zip = Join-Path $cargoOutput "$name.zip"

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
if ($exporters) { Copy-Item -LiteralPath $exporters -Destination (Join-Path $folder 'exporters') -Recurse }
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination $folder
Copy-Item -LiteralPath (Join-Path $root 'THIRD_PARTY_NOTICES.md') -Destination $folder
@'
Meridian for Windows

1. Unzip this folder anywhere.
2. Double-click Meridian.exe.
3. Sign in with a Microsoft account that owns Minecraft: Java Edition, then press Install Game.

Your worlds, profiles and settings are kept in %APPDATA%\Meridian.
To remove Meridian, delete this folder and %APPDATA%\Meridian.
Meridian is built on Horizon. Licences and credits: LICENSE and THIRD_PARTY_NOTICES.md.
'@ | Set-Content -LiteralPath (Join-Path $folder 'README.txt') -Encoding utf8

if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
Compress-Archive -Path (Join-Path $folder '*') -DestinationPath $zip
Write-Host "Built $zip"
