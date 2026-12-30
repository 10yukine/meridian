#Requires -Version 7.4
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. (Join-Path $PSScriptRoot '../CxxRuntime.ps1')
if (!$env:ANDROID_HOME) { throw 'Set ANDROID_HOME to the Android SDK directory.' }
$ndk = if ($env:ANDROID_NDK_HOME) { $env:ANDROID_NDK_HOME } else {
    Join-Path $env:ANDROID_HOME 'ndk/28.2.13676358'
}
$toolchain = Join-Path $ndk 'toolchains/llvm/prebuilt/windows-x86_64'
$readelf = Join-Path $toolchain 'bin/llvm-readelf.exe'
$strip = Join-Path $toolchain 'bin/llvm-strip.exe'
$source = Join-Path $toolchain 'sysroot/usr/lib/aarch64-linux-android/libc++_shared.so'
$zipalign = Join-Path $env:ANDROID_HOME 'build-tools/36.0.0/zipalign.exe'

$work = [IO.Directory]::CreateTempSubdirectory('meridian-cxx-fixture-').FullName
$raw = Join-Path $work 'stored.apk'
$aligned = Join-Path $work 'aligned.apk'
$bad = Join-Path $work 'changed-segment.so'
$staged = Join-Path $work 'libc++_shared.so'
try {
    $sourceHash = (Get-FileHash -LiteralPath $source).Hash
    $staged = Copy-MeridianReleaseCxxRuntime -Original $source -Stage $work -Strip $strip -Readelf $readelf
    $originalSize = (Get-Item -LiteralPath $source).Length
    $strippedSize = (Get-Item -LiteralPath $staged).Length
    if ($strippedSize -ge $originalSize -or (Get-FileHash -LiteralPath $source).Hash -cne $sourceHash) {
        throw 'Staged runtime was not reduced or the original NDK file was mutated.'
    }

    $entryName = 'lib/arm64-v8a/libc++_shared.so'
    $zip = [IO.Compression.ZipFile]::Open($raw, [IO.Compression.ZipArchiveMode]::Create)
    try {
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $zip, $staged, $entryName, [IO.Compression.CompressionLevel]::NoCompression)
    } finally { $zip.Dispose() }
    & $zipalign -P 16 -f 4 $raw $aligned
    & $zipalign -c -P 16 4 $aligned
    $zip = [IO.Compression.ZipFile]::OpenRead($aligned)
    try {
        $entry = $zip.GetEntry($entryName)
        if (!$entry -or $entry.Length -ne $strippedSize -or $entry.CompressedLength -ne $strippedSize) {
            throw 'Missing or compressed 16KiB-aligned ARM64 runtime.'
        }
        $stream = $entry.Open()
        try { $hash = (Get-FileHash -InputStream $stream).Hash } finally { $stream.Dispose() }
        if ($hash -cne (Get-FileHash -LiteralPath $staged).Hash) { throw 'Packaged runtime bytes changed.' }
    } finally { $zip.Dispose() }

    $bytes = [IO.File]::ReadAllBytes($staged)
    # The first NDK PT_LOAD contains the ELF header and begins at offset zero.
    # Change a mapped byte past the ELF and program headers.
    $bytes[2048] = $bytes[2048] -bxor 1
    [IO.File]::WriteAllBytes($bad, $bytes)
    try {
        Assert-MeridianCxxRuntimeUnchanged -Original $source -Stripped $bad -Readelf $readelf
        throw 'A changed loadable segment was accepted.'
    } catch {
        if ($_.Exception.Message -notmatch '^NDK runtime segment \d+ changed') { throw }
    }
    Write-Output "Runtime fixture passed: $originalSize -> $strippedSize bytes; stored and 16KiB-aligned."
} finally {
    foreach ($path in $raw, $aligned, $bad, $staged) {
        if (Test-Path -LiteralPath $path -PathType Leaf) { Remove-Item -LiteralPath $path }
    }
    [IO.Directory]::Delete($work)
}
