# Tests only disposable files. Two different launcher fixtures signal their version
# after startup; failed, missing and altered handoffs must preserve the old install.
$ErrorActionPreference = 'Stop'
$testRoot = Join-Path ([IO.Path]::GetTempPath()) ("meridian updater test " + [guid]::NewGuid())
$helper = Join-Path $PSScriptRoot 'handoff.ps1'
$onWindows = $env:OS -eq 'Windows_NT'
$engine = (Get-Process -Id $PID).Path
$env:POWERSHELL_TELEMETRY_OPTOUT = '1'
$env:POWERSHELL_UPDATECHECK = 'Off'

function New-Fixture([string]$Version) {
    $path = Join-Path $testRoot "$Version.exe"
    if ($onWindows) {
        $code = @'
using System;
using System.Diagnostics;
using System.IO;
class Launcher {
    static int Main() {
        var root = AppDomain.CurrentDomain.BaseDirectory;
        var id = Environment.GetEnvironmentVariable("MERIDIAN_UPDATE_ID");
        if (String.IsNullOrEmpty(id)) {
            File.WriteAllText(Path.Combine(root, "recovered"), "VERSION");
            return 0;
        }
        if (File.Exists(Path.Combine(root, "fail-first-frame"))) return 19;
        var receipt = Path.Combine(root, "meridian-update-" + id, "ready-" + Process.GetCurrentProcess().Id);
        File.WriteAllText(receipt, "VERSION");
        return 0;
    }
}
'@
        $source = Join-Path $testRoot "$Version.cs"
        [IO.File]::WriteAllText($source, $code.Replace('VERSION', $Version))
        $compiler = Join-Path $env:SystemRoot 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
        & $compiler /nologo /target:winexe "/out:$path" $source
        if ($LASTEXITCODE -ne 0) { throw 'Could not build the Windows fixture.' }
    } else {
        # Exercise actual PowerShell file replacement on Linux without a GUI or Wine.
        $code = @'
#!/bin/sh
if [ -z "$MERIDIAN_UPDATE_ID" ]; then
    printf '%s' 'VERSION' > recovered
    exit 0
fi
if [ -f fail-first-frame ]; then exit 19; fi
printf '%s' 'VERSION' > "meridian-update-$MERIDIAN_UPDATE_ID/ready-$$"
'@
        [IO.File]::WriteAllText($path, $code.Replace('VERSION', $Version).Replace("`r", ''))
        & chmod +x $path
    }
}

function Check-Scenario([string]$Case) {
    $install = Join-Path $testRoot "install $Case"
    $stage = Join-Path $install ("meridian-update-" + [guid]::NewGuid().ToString('N'))
    $files = Join-Path $stage 'files'
    foreach ($root in $install, $files) {
        $version = if ($root -eq $install) { '0.1.6' } else { '0.1.7' }
        foreach ($side in 'client', 'server') {
            $dir = Join-Path $root "exporters/$side/dev/horizonlab/parity"
            New-Item -ItemType Directory -Path $dir -Force | Out-Null
            [IO.File]::WriteAllText((Join-Path $dir 'PrepareWorker.class'), $version)
        }
        Copy-Item -LiteralPath (Join-Path $testRoot "$version.exe") -Destination (Join-Path $root 'Meridian.exe')
        foreach ($name in @('horizon-wasm-std.wasm','LICENSE','THIRD_PARTY_NOTICES.md','README.txt','exporters/manifest.json')) {
            [IO.File]::WriteAllText((Join-Path $root $name), $version)
        }
    }
    $checksums = @{}
    foreach ($item in Get-ChildItem -LiteralPath $files -Recurse -Force -File) {
        $name = $item.FullName.Substring($files.Length + 1).Replace('\','/')
        $checksums[$name] = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash
    }
    $manifest = Join-Path $stage 'checksums.json'
    [IO.File]::WriteAllText($manifest, ($checksums | ConvertTo-Json -Compress))
    $digest = (Get-FileHash -LiteralPath $manifest -Algorithm SHA256).Hash
    $target = '0.1.7'
    $unrelated = Join-Path $install 'user-data.txt'
    [IO.File]::WriteAllText($unrelated, 'keep')
    switch ($Case) {
        'rollback' { [IO.File]::WriteAllText((Join-Path $install 'fail-first-frame'), '') }
        'wrong-version' { $target = '0.1.8' }
        'unrecognized' { [IO.File]::WriteAllText((Join-Path $install 'exporters/user-data'), 'keep') }
        'tamper' { [IO.File]::WriteAllText((Join-Path $files 'README.txt'), 'changed') }
        'manifest' { [IO.File]::AppendAllText($manifest, ' ') }
        'missing' { Remove-Item -LiteralPath (Join-Path $files 'README.txt') }
        'extra' { [IO.File]::WriteAllText((Join-Path $files 'extra.txt'), 'changed') }
    }
    # Windows PowerShell 5.1 surfaces redirected native stderr as NativeCommandError.
    # Negative scenarios intentionally return nonzero: check the exit code ourselves.
    $ErrorActionPreference = 'Continue'
    $helperOutput = & $engine -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $helper $stage $install 999999 $digest $target 2>&1
    $result = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    $success = $Case -eq 'success'
    if (($result -eq 0) -ne $success) { throw "Unexpected helper status ($Case) $result $helperOutput" }
    $expected = if ($success) { '0.1.7' } else { '0.1.6' }
    $installedHash = (Get-FileHash -LiteralPath (Join-Path $install 'Meridian.exe') -Algorithm SHA256).Hash
    $expectedHash = (Get-FileHash -LiteralPath (Join-Path $testRoot "$expected.exe") -Algorithm SHA256).Hash
    if ($installedHash -ne $expectedHash) { throw "Wrong executable after $Case." }
    foreach ($name in @('LICENSE', 'README.txt','horizon-wasm-std.wasm','THIRD_PARTY_NOTICES.md',
        'exporters/manifest.json', 'exporters/server/dev/horizonlab/parity/PrepareWorker.class')) {
        if ([IO.File]::ReadAllText((Join-Path $install $name)) -ne $expected) { throw "Incorrect $name after $Case." }
    }
    if ($success) {
        if (!(Test-Path -LiteralPath (Join-Path $stage 'backup/Meridian.exe'))) { throw 'No previous executable.' }
    } else {
        $marker = Join-Path $install 'recovered'
        for ($i = 0; $i -lt 100 -and !(Test-Path -LiteralPath $marker); $i++) { Start-Sleep -Milliseconds 50 }
        if ([IO.File]::ReadAllText($marker) -ne '0.1.6') { throw "Did not restore the launcher after $Case." }
        if ($Case -in 'rollback','wrong-version' -and !(Test-Path -LiteralPath (Join-Path $stage 'backup'))) {
            throw 'The test never reached replacement.'
        }
    }
    if ($Case -eq 'unrecognized' -and [IO.File]::ReadAllText((Join-Path $install 'exporters/user-data')) -ne 'keep') {
        throw 'User exporters were modified.'
    }
    if ([IO.File]::ReadAllText($unrelated) -ne 'keep') { throw 'Unrelated data was changed.' }
    Write-Host "PASS $Case"
}

try {
    New-Item -ItemType Directory -Path $testRoot | Out-Null
    New-Fixture '0.1.6'
    New-Fixture '0.1.7'
    foreach ($case in 'success', 'rollback', 'wrong-version', 'unrecognized', 'tamper', 'manifest', 'missing', 'extra') {
        Check-Scenario $case
    }
} finally {
    if ([IO.Path]::GetDirectoryName($testRoot) -eq [IO.Path]::GetTempPath().TrimEnd('\','/')) {
        Remove-Item -LiteralPath $testRoot -Recurse -Force
    }
}
