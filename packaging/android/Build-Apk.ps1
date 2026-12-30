#Requires -Version 7.4
[CmdletBinding()]
param(
    [ValidateSet('release', 'fast')]
    [string]$Profile = 'release',
    [string]$LibraryPath,
    # The other Minecraft version's engine (libmeridian_264.so), for an app that plays both.
    [string]$EngineLibraryPath,
    [string]$OutputDirectory,
    [switch]$Release,
    [int]$VersionCode,
    [string]$VersionName
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. (Join-Path $PSScriptRoot 'ProfileLinks.ps1')
. (Join-Path $PSScriptRoot 'CxxRuntime.ps1')
$profileLinks = Get-MeridianProfileLinkGate -Release ([bool]$Release) -OptIn $env:MERIDIAN_PROFILE_LINKS_VERIFIED
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$cargoOutput = if ($env:CARGO_TARGET_DIR) {
    [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR, $root)
} else {
    Join-Path $root 'target'
}
$launcherToml = Join-Path $root 'crates/meridian-launcher/Cargo.toml'
$crateVersion = [regex]::Match((Get-Content -LiteralPath $launcherToml -Raw), '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
if (!$crateVersion) { throw 'Missing version in crates/meridian-launcher/Cargo.toml.' }

if ($Release) {
    if ($VersionCode -lt 1 -or [string]::IsNullOrWhiteSpace($VersionName)) {
        throw 'Release builds require -VersionCode (a positive integer) and -VersionName.'
    }
    if ($VersionName -ne $crateVersion) {
        throw "-VersionName $VersionName does not match the launcher version $crateVersion; bump version in crates/meridian-launcher/Cargo.toml first."
    }
    foreach ($name in 'MERIDIAN_RELEASE_KEYSTORE', 'MERIDIAN_RELEASE_KEY_ALIAS',
        'MERIDIAN_RELEASE_STORE_PASS', 'MERIDIAN_RELEASE_KEY_PASS') {
        if ([string]::IsNullOrEmpty([Environment]::GetEnvironmentVariable($name))) {
            throw "Set $name before building a release APK."
        }
    }
    if (!(Test-Path -LiteralPath $env:MERIDIAN_RELEASE_KEYSTORE -PathType Leaf)) {
        throw 'MERIDIAN_RELEASE_KEYSTORE must point to an existing keystore file.'
    }
    $keystore = (Resolve-Path -LiteralPath $env:MERIDIAN_RELEASE_KEYSTORE).Path
    # apksigner reads the password values directly from the environment.
    $signing = @('--ks', $keystore, '--ks-key-alias', $env:MERIDIAN_RELEASE_KEY_ALIAS,
        '--ks-pass', 'env:MERIDIAN_RELEASE_STORE_PASS', '--key-pass', 'env:MERIDIAN_RELEASE_KEY_PASS')
} elseif ($PSBoundParameters.ContainsKey('VersionCode') -or $PSBoundParameters.ContainsKey('VersionName')) {
    throw '-VersionCode and -VersionName require -Release.'
}

if (!$env:ANDROID_HOME) { throw 'Set ANDROID_HOME to the Android SDK directory.' }
$tools = Join-Path $env:ANDROID_HOME 'build-tools/36.0.0'
$platform = Join-Path $env:ANDROID_HOME 'platforms/android-36/android.jar'
$ndk = if ($env:ANDROID_NDK_HOME) { $env:ANDROID_NDK_HOME } else {
    Join-Path $env:ANDROID_HOME 'ndk/28.2.13676358'
}
$toolchain = Join-Path $ndk 'toolchains/llvm/prebuilt/windows-x86_64'
$readelf = Join-Path $toolchain 'bin/llvm-readelf.exe'
$strip = Join-Path $toolchain 'bin/llvm-strip.exe'
$clang = Join-Path $toolchain 'bin/aarch64-linux-android26-clang.cmd'
$cxx = Join-Path $toolchain 'sysroot/usr/lib/aarch64-linux-android/libc++_shared.so'
$aapt2 = Join-Path $tools 'aapt2.exe'
$zipalign = Join-Path $tools 'zipalign.exe'
$apksigner = Join-Path $tools 'apksigner.bat'
$d8 = Join-Path $tools 'd8.bat'
foreach ($required in $aapt2, $zipalign, $apksigner, $d8, $readelf, $strip, $clang, $cxx, $platform) {
    if (!(Test-Path -LiteralPath $required -PathType Leaf)) {
        throw "Android SDK file is missing: $required"
    }
}
Get-Command javac -ErrorAction Stop | Out-Null

if ($LibraryPath -and !$OutputDirectory) {
    throw 'Pass -OutputDirectory with -LibraryPath to keep fixture APKs separate from the normal output.'
}
if (!$LibraryPath) {
    if (!(Test-Path -LiteralPath (Join-Path $root 'crates/meridian-android/Cargo.toml'))) {
        throw 'The meridian-android crate has not landed yet. Supply -LibraryPath to exercise packaging.'
    }
    $previousNdk = $env:ANDROID_NDK_HOME
    $previousClientId = $env:HORIZON_MSA_CLIENT_ID
    $previousRelease = $env:MERIDIAN_RELEASE
    $previousGameBuildId = $env:MERIDIAN_GAME_BUILD_ID
    $previousWasmStd = $env:MERIDIAN_WASM_STD
    $previousLogicalZoom = $env:MERIDIAN_BUILTIN_LOGICAL_ZOOM
    $previousExportersZip = $env:MERIDIAN_EXPORTERS_ZIP
    $previousBedrockHud = $env:MERIDIAN_BUILTIN_BEDROCK_HUD
    Push-Location -LiteralPath $root
    try {
        $env:ANDROID_NDK_HOME = $ndk
        # Release builds follow Minecraft's EULA (meridian-launcher RELEASE); dev builds stay open.
        $env:MERIDIAN_RELEASE = if ($Release) { '1' } else { $null }
        # Native bundles are made from a committed source archive. A dirty APK cannot claim that identity.
        $worktreeChanges = git status --porcelain
        $env:MERIDIAN_GAME_BUILD_ID = if (!$worktreeChanges) {
            (git rev-parse --verify HEAD).Trim()
        } else {
            $null
        }
        if ($null -eq $previousClientId) {
            $env:HORIZON_MSA_CLIENT_ID = 'a3834636-8758-4bc7-9767-35c8ccc9d45d'
        } elseif ([string]::IsNullOrWhiteSpace($previousClientId)) {
            Write-Warning 'Microsoft sign-in disabled.'
        }
        # The game's wasm std member and built-in mods are carried in libmeridian.so
        # (crates/meridian-android/build.rs). They are rebuilt with every APK so they match this tree.
        cargo build --locked -p cargo-horizon-mod --target-dir $cargoOutput
        $horizonModTool = Join-Path $cargoOutput 'debug/cargo-horizon-mod.exe'
        $wasmStd = Join-Path $cargoOutput 'horizon-wasm-std.wasm'
        & $horizonModTool wasm-std $wasmStd
        $env:MERIDIAN_WASM_STD = $wasmStd

        $logicalZoomDir = Join-Path $root 'mods/logical-zoom'
        $logicalZoomManifest = Join-Path $logicalZoomDir 'horizon-mod.toml'
        $logicalZoomManifestBackup = [IO.File]::ReadAllBytes($logicalZoomManifest)
        $logicalZoomWasm = Join-Path $logicalZoomDir 'mod.wasm'
        $logicalZoom = Join-Path $cargoOutput 'logical_zoom.hmod'
        Push-Location -LiteralPath $logicalZoomDir
        try {
            & $horizonModTool build --wasm
        } finally {
            Pop-Location
            [IO.File]::WriteAllBytes($logicalZoomManifest, $logicalZoomManifestBackup)
            if (Test-Path -LiteralPath $logicalZoomWasm -PathType Leaf) {
                Remove-Item -LiteralPath $logicalZoomWasm -Force
            }
        }
        Copy-Item -LiteralPath (Join-Path $logicalZoomDir 'target/horizon-mod/logical_zoom.hmod') -Destination $logicalZoom -Force
        $env:MERIDIAN_BUILTIN_LOGICAL_ZOOM = $logicalZoom

        $exportersZip = Join-Path $cargoOutput 'exporters.zip'
        if (Test-Path -LiteralPath $exportersZip -PathType Leaf) {
            Remove-Item -LiteralPath $exportersZip -Force
        }
        try {
            cargo build --locked -p horizon-prepare --target-dir $cargoOutput
            $prepareExe = Join-Path $cargoOutput 'debug/horizon-prepare.exe'
            $compileOut = & $prepareExe compile-exporters --root $root
            $exportersDir = ($compileOut | Select-Object -Last 1).Trim()
            $exportersManifest = Join-Path $exportersDir 'manifest.json'
            if (!(Test-Path -LiteralPath $exportersManifest -PathType Leaf)) {
                throw "Missing exporters manifest: $exportersManifest"
            }
            $manifestJson = Get-Content -LiteralPath $exportersManifest -Raw | ConvertFrom-Json -AsHashtable
            $classes = $manifestJson['classes']
            if (!$classes -or $classes.Count -eq 0) {
                throw "Empty exporter bundle at $exportersDir"
            }
            $archive = [IO.Compression.ZipFile]::Open($exportersZip, [IO.Compression.ZipArchiveMode]::Create)
            try {
                [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                    $archive, $exportersManifest, 'manifest.json',
                    [IO.Compression.CompressionLevel]::Optimal
                ) | Out-Null
                foreach ($name in $classes.Keys) {
                    if ($name.Contains('..') -or $name.Contains('\') -or
                        ((!$name.StartsWith('server/dev/horizonlab/parity/') -and !$name.StartsWith('client/dev/horizonlab/parity/')) -or !$name.EndsWith('.class'))) {
                        throw "Non-Horizon class in exporter bundle: $name"
                    }
                    $classPath = Join-Path $exportersDir $name
                    [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                        $archive, $classPath, $name,
                        [IO.Compression.CompressionLevel]::Optimal
                    ) | Out-Null
                }
            } finally {
                $archive.Dispose()
            }
            $env:MERIDIAN_EXPORTERS_ZIP = $exportersZip
        } catch {
            if (Test-Path -LiteralPath $exportersZip -PathType Leaf) {
                Remove-Item -LiteralPath $exportersZip -Force
            }
            if ($Release) {
                throw
            }
            Write-Warning "Precompiled exporters skipped: $($_.Exception.Message)"
        }

        $bedrockHudDir = Join-Path $root 'mods/bedrock-hud'
        $bedrockHudManifest = Join-Path $bedrockHudDir 'horizon-mod.toml'
        $bedrockHudManifestBackup = [IO.File]::ReadAllBytes($bedrockHudManifest)
        $bedrockHudWasm = Join-Path $bedrockHudDir 'mod.wasm'
        $bedrockHud = Join-Path $cargoOutput 'meridian_bedrock_hud.hmod'
        Push-Location -LiteralPath $bedrockHudDir
        try {
            & $horizonModTool build --wasm
        } finally {
            Pop-Location
            [IO.File]::WriteAllBytes($bedrockHudManifest, $bedrockHudManifestBackup)
            if (Test-Path -LiteralPath $bedrockHudWasm -PathType Leaf) {
                Remove-Item -LiteralPath $bedrockHudWasm -Force
            }
        }
        Copy-Item -LiteralPath (Join-Path $bedrockHudDir 'target/horizon-mod/meridian_bedrock_hud.hmod') -Destination $bedrockHud -Force
        $env:MERIDIAN_BUILTIN_BEDROCK_HUD = $bedrockHud

        $buildEnvFile = Join-Path $cargoOutput 'android/meridian-build-env.json'
        Remove-Item -LiteralPath $buildEnvFile -Force -ErrorAction Ignore
        cargo ndk -t arm64-v8a -P 26 build --locked -p meridian-android --profile $Profile --target-dir $cargoOutput
        # tools/meridian_native_build.py builds native bundles with exactly this environment.
        New-Item -ItemType Directory -Force -Path (Split-Path $buildEnvFile) | Out-Null
        [ordered]@{
            HORIZON_MSA_CLIENT_ID = $env:HORIZON_MSA_CLIENT_ID
            MERIDIAN_RELEASE = [bool]$Release
            MERIDIAN_GAME_BUILD_ID = $env:MERIDIAN_GAME_BUILD_ID
            MERIDIAN_WASM_STD = $env:MERIDIAN_WASM_STD
            MERIDIAN_BUILTIN_LOGICAL_ZOOM = $env:MERIDIAN_BUILTIN_LOGICAL_ZOOM
            MERIDIAN_EXPORTERS_ZIP = $env:MERIDIAN_EXPORTERS_ZIP
            MERIDIAN_BUILTIN_BEDROCK_HUD = $env:MERIDIAN_BUILTIN_BEDROCK_HUD
        } | ConvertTo-Json | Set-Content -LiteralPath $buildEnvFile -Encoding utf8NoBOM
    } finally {
        $env:ANDROID_NDK_HOME = $previousNdk
        $env:HORIZON_MSA_CLIENT_ID = $previousClientId
        $env:MERIDIAN_RELEASE = $previousRelease
        $env:MERIDIAN_GAME_BUILD_ID = $previousGameBuildId
        $env:MERIDIAN_WASM_STD = $previousWasmStd
        $env:MERIDIAN_BUILTIN_LOGICAL_ZOOM = $previousLogicalZoom
        $env:MERIDIAN_EXPORTERS_ZIP = $previousExportersZip
        $env:MERIDIAN_BUILTIN_BEDROCK_HUD = $previousBedrockHud
        Pop-Location
    }
    $LibraryPath = Join-Path $cargoOutput "aarch64-linux-android/$Profile/libmeridian.so"
}

# Both engines' libraries pass the same checks.
function Assert-MeridianLibrary([string]$Path, [string[]]$Exports) {
    $symbols = & $readelf --dyn-syms --wide $Path
    Assert-MeridianProfileLinkNative -SymbolRows $symbols -Enabled $profileLinks
    $elf = & $readelf -h -lW $Path
    $segments = @($elf -match '^\s*LOAD\s')
    if (!($elf -match '^\s*Machine:\s*AArch64\s*$') -or
        !($elf -match '^\s*Type:\s*DYN\b') -or $segments.Length -eq 0) {
        throw "Expected an AArch64 shared library: $Path"
    }
    foreach ($segment in $segments) {
        if ($segment -notmatch '\s0x([0-9a-f]+)\s*$' -or
            [Convert]::ToInt64($Matches[1], 16) -lt 16384) {
            throw "The library's LOAD segments must be aligned for 16 KB pages: $segment"
        }
    }
    foreach ($export in $Exports) {
        if (!($symbols -match "\s+GLOBAL\s+DEFAULT\s+\d+\s+$export\s*$")) {
            throw "The library does not export ${export}: $Path"
        }
    }
}

$exports = 'ANativeActivity_onCreate', 'meridian_on_create'
$library = (Resolve-Path -LiteralPath $LibraryPath).Path
Assert-MeridianLibrary $library $exports
$engine = if ($EngineLibraryPath) { (Resolve-Path -LiteralPath $EngineLibraryPath).Path }
if ($engine) { Assert-MeridianLibrary $engine ($exports + 'meridian_engine_prepare_v1') }

if (!$OutputDirectory) { $OutputDirectory = Join-Path $cargoOutput 'android' }
[IO.Directory]::CreateDirectory($OutputDirectory) | Out-Null
$out = (Resolve-Path -LiteralPath $OutputDirectory).Path
$apkName = if ($Release) { 'meridian-release-arm64-v8a.apk' } else { 'meridian-dev-arm64-v8a.apk' }
$apk = Join-Path $out $apkName
if (!$Release) {
    $debugKey = Join-Path $HOME '.android/meridian-debug.keystore'
    if (!(Test-Path -LiteralPath $debugKey -PathType Leaf)) {
        [IO.Directory]::CreateDirectory((Split-Path -Parent $debugKey)) | Out-Null
        keytool -genkeypair -storetype PKCS12 -keystore $debugKey -storepass android -keypass android `
            -alias meridian-debug -keyalg RSA -keysize 2048 -validity 10000 -dname 'CN=Meridian Debug'
    }
    $signing = @('--ks', $debugKey, '--ks-key-alias', 'meridian-debug',
        '--ks-pass', 'pass:android', '--key-pass', 'pass:android')
}

$work = [IO.Directory]::CreateTempSubdirectory('meridian-apk-').FullName
$unsigned = Join-Path $work 'unsigned.apk'
$aligned = Join-Path $work 'aligned.apk'
$signed = Join-Path $work 'signed.apk'
$java = Join-Path $work 'libmeridian_java.so'
# Two engines are compressed to keep the download small; Android unpacks both at install.
$engineCompression = if ($engine) {
    [IO.Compression.CompressionLevel]::Optimal
} else {
    [IO.Compression.CompressionLevel]::NoCompression
}
$classes = Join-Path $work 'classes'
try {
    if ($Release) {
        # The symbol tables (~46 MB) only name functions in crash reports, and Android keeps the
        # library twice (in the APK and extracted): ship it without them, and keep a copy that
        # has them next to the APK for reading crash reports.
        $symbols = Join-Path $out 'symbols'
        [IO.Directory]::CreateDirectory($symbols) | Out-Null
        $named = Join-Path $symbols "libmeridian-$VersionName.so"
        Copy-Item -LiteralPath $library -Destination $named -Force
        $library = Join-Path $work 'libmeridian.so'
        & $strip --strip-all -o $library $named
        if ($LASTEXITCODE -ne 0) { throw 'llvm-strip failed.' }
        if ($engine) {
            $named = Join-Path $symbols "libmeridian_264-$VersionName.so"
            Copy-Item -LiteralPath $engine -Destination $named -Force
            $engine = Join-Path $work 'libmeridian_264.so'
            & $strip --strip-all -o $engine $named
            if ($LASTEXITCODE -ne 0) { throw 'llvm-strip failed.' }
        }
    }
    $runtime = if ($Release) {
        Copy-MeridianReleaseCxxRuntime -Original $cxx -Stage $work -Strip $strip -Readelf $readelf
    } else { $cxx }
    & $clang (Join-Path $PSScriptRoot 'Java-Launcher.c') -ldl -o $java
    # MeridianActivity (java/) as classes.dex, with Starling's javac and d8 flags.
    $sources = (Get-ChildItem -LiteralPath (Join-Path $PSScriptRoot 'java') -Recurse -Filter *.java).FullName
    javac --release 8 -nowarn '-Xlint:-options' -classpath $platform -d $classes $sources
    $compiled = (Get-ChildItem -LiteralPath $classes -Recurse -Filter *.class).FullName
    & $d8 --release --min-api 26 --lib $platform --output $work $compiled
    $manifest = Join-Path $work 'AndroidManifest.xml'
    $xml = [xml](Get-Content -LiteralPath (Join-Path $PSScriptRoot 'AndroidManifest.xml') -Raw)
    $android = 'http://schemas.android.com/apk/res/android'
    $null = $xml.manifest.SetAttribute('versionName', $android, $crateVersion)
    if ($Release) {
        $xml.manifest.SetAttribute('package', 'io.github.u10yukine.meridian')
        $null = $xml.manifest.SetAttribute('versionCode', $android, [string]$VersionCode)
        $null = $xml.manifest.application.SetAttribute('label', $android, 'Meridian')
        $null = $xml.manifest.application.SetAttribute('debuggable', $android, 'false')
        # Private content providers use the installed package name in both build flavors.
        foreach ($provider in $xml.manifest.application.provider) {
            $authority = $provider.GetAttribute('authorities', $android)
            if (!$authority.StartsWith('io.github.u10yukine.meridian.dev.')) { throw 'Unexpected provider authority.' }
            $provider.SetAttribute('authorities', $android, $authority.Replace('.meridian.dev.', '.meridian.')) | Out-Null
        }
    }
    Add-MeridianProfileLinkFilter -Manifest $xml -Enabled $profileLinks -FilterPath (Join-Path $PSScriptRoot 'ProfileLinks.intent-filter.xml')
    $xml.Save($manifest)
    if ($Release) {
        if ((Get-Content -LiteralPath $manifest -Raw) -match '\bio\.github\.u10yukine\.meridian\.dev\b') { throw 'The release manifest still names the .dev package.' }
        $finalManifest = Get-Content -LiteralPath $manifest -Raw
        if ($finalManifest -match 'debuggable\s*=\s*"true"' -or $finalManifest -notmatch 'debuggable\s*=\s*"false"') { throw 'The release manifest is still debuggable.' }
    }
    $resources = Join-Path $work 'res.zip'
    & $aapt2 compile --dir (Join-Path $PSScriptRoot 'res') -o $resources
    & $aapt2 link -o $unsigned --manifest $manifest -I $platform $resources
    $zip = [IO.Compression.ZipFile]::Open($unsigned, [IO.Compression.ZipArchiveMode]::Update)
    try {
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $zip, $library, 'lib/arm64-v8a/libmeridian.so', $engineCompression
        ) | Out-Null
        if ($engine) {
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $zip, $engine, 'lib/arm64-v8a/libmeridian_264.so', $engineCompression
            ) | Out-Null
        }
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $zip, (Join-Path $work 'classes.dex'), 'classes.dex'
        ) | Out-Null
        foreach ($native in $java, $runtime) {
            $name = Split-Path -Leaf $native
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $zip, $native, "lib/arm64-v8a/$name",
                [IO.Compression.CompressionLevel]::NoCompression
            ) | Out-Null
        }
    } finally {
        $zip.Dispose()
    }
    & $zipalign -P 16 -f 4 $unsigned $aligned
    & $apksigner sign @signing --v4-signing-enabled false --out $signed $aligned
    & $apksigner verify $signed
    & $zipalign -c -P 16 4 $signed
    Move-Item -LiteralPath $signed -Destination $apk -Force
    Write-Output $apk
} finally {
    foreach ($file in $unsigned, $aligned, $signed, $java) {
        if (Test-Path -LiteralPath $file -PathType Leaf) { Remove-Item -LiteralPath $file }
    }
    [IO.Directory]::Delete($work, $true)
}
