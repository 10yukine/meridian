# Tests only disposable files. Two different launcher fixtures signal their version
# after startup; failed, missing and altered handoffs must preserve the old install.
# A fixture given an argument stays running, as a game does. The helper runs from the staging
# folder, as the launcher starts it, and removes that folder.
$ErrorActionPreference = 'Stop'
$testRoot = Join-Path ([IO.Path]::GetTempPath()) ("meridian updater test " + [guid]::NewGuid().ToString('N').Substring(0, 8))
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
    static int Main(string[] args) {
        if (args.Length > 0) {
            System.Threading.Thread.Sleep(120000);
            return 0;
        }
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

# A folder as a release lays it out. $Engines are the further Minecraft versions it carries.
function New-Package([string]$Root, [string]$Version, [string[]]$Engines, [bool]$Mods) {
    $programs = @('') + @($Engines | Where-Object { $_ } | ForEach-Object { "engines/$_/" })
    foreach ($prefix in $programs) {
        $files = @('horizon-wasm-std.wasm', 'exporters/manifest.json',
            'exporters/client/dev/horizonlab/parity/PrepareWorker.class',
            'exporters/server/dev/horizonlab/parity/PrepareWorker.class')
        if ($Mods) { $files += 'builtin-mods/logical_zoom.hmod' }
        if ($prefix -eq '') { $files += 'LICENSE', 'THIRD_PARTY_NOTICES.md', 'README.txt' }
        foreach ($name in $files) {
            $path = Join-Path $Root "$prefix$name"
            New-Item -ItemType Directory -Path (Split-Path $path) -Force | Out-Null
            [IO.File]::WriteAllText($path, $Version)
        }
        Copy-Item -LiteralPath (Join-Path $testRoot "$Version.exe") -Destination (Join-Path $Root "${prefix}Meridian.exe")
    }
}

# Every folder and file with its contents, without the updater's and the test's own.
function Get-Tree([string]$Root) {
    $entries = foreach ($item in Get-ChildItem -LiteralPath $Root -Recurse -Force) {
        $name = $item.FullName.Substring($Root.Length + 1).Replace('\','/')
        if ($name -match '^(meridian-update-|(recovered|user-data\.txt|fail-first-frame)$)') { continue }
        if ($item.PSIsContainer) { "$name/" }
        else { "$name $((Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash)" }
    }
    ($entries | Sort-Object) -join "`n"
}

function Check-Scenario([string]$Case) {
    $install = Join-Path $testRoot "install $Case"
    $stage = Join-Path $install ("meridian-update-" + [guid]::NewGuid().ToString('N'))
    $files = Join-Path $stage 'files'
    $old = if ($Case -eq 'fresh') { @() } else { @('26.2', '26.4.1') }
    $new = if ($Case -eq 'dropped') { @() } else { @('26.4.1') }
    New-Package $install '0.1.6' $old ($Case -ne 'fresh')
    New-Package $files '0.1.7' $new ($Case -ne 'dropped')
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
        'foreign-engine' { [IO.File]::WriteAllText((Join-Path $install 'engines/26.4.1/user.dat'), 'keep') }
        'foreign-mods' { [IO.File]::WriteAllText((Join-Path $install 'builtin-mods/notes.txt'), 'keep') }
        'own-mod' { [IO.File]::WriteAllText((Join-Path $install 'builtin-mods/mine.hmod'), 'keep') }
        'own-engine-mod' { [IO.File]::WriteAllText((Join-Path $install 'engines/26.4.1/builtin-mods/mine.hmod'), 'keep') }
        'tamper' { [IO.File]::WriteAllText((Join-Path $files 'README.txt'), 'changed') }
        'manifest' { [IO.File]::AppendAllText($manifest, ' ') }
        'missing' { Remove-Item -LiteralPath (Join-Path $files 'README.txt') }
        'extra' { [IO.File]::WriteAllText((Join-Path $files 'extra.txt'), 'changed') }
    }
    $success = $Case -in 'success', 'fresh', 'dropped', 'own-mod', 'own-engine-mod', 'held'
    # A release without mods, or one mod short, keeps the backup; so does a file that won't go.
    $kept = $Case -in 'dropped', 'own-mod', 'own-engine-mod', 'held'
    $staged = Join-Path $stage 'handoff.ps1'
    Copy-Item -LiteralPath $helper -Destination $staged
    $expected = Get-Tree $(if ($success) { $files } else { $install })
    $running = $null
    $lock = $null
    try {
        if ($Case -like 'running-*') {
            $program = if ($Case -eq 'running-main') { 'Meridian.exe' } else { 'engines/26.4.1/Meridian.exe' }
            $running = Start-Process -FilePath (Join-Path $install $program) -ArgumentList 'game' -PassThru
        }
        # Held open, the file keeps its folder from being renamed, with others already swapped.
        if ($Case -eq 'locked') {
            $lock = [IO.File]::Open((Join-Path $install 'engines/26.4.1/horizon-wasm-std.wasm'), 'Open', 'Read', 'Read')
        }
        if ($Case -eq 'held') { $lock = [IO.File]::Open($manifest, 'Open', 'Read', 'Read') }
        # Windows PowerShell 5.1 surfaces redirected native stderr as NativeCommandError.
        # Negative scenarios intentionally return nonzero: check the exit code ourselves.
        $ErrorActionPreference = 'Continue'
        $helperOutput = & $engine -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $staged $stage $install 999999 $digest $target 2>&1
        $result = $LASTEXITCODE
        $ErrorActionPreference = 'Stop'
        if ($running -and $running.HasExited) { throw "The running program of $Case ended early." }
    } finally {
        if ($lock) { $lock.Dispose() }
        if ($running -and !$running.HasExited) { $running.Kill(); $running.WaitForExit() }
    }
    if (($result -eq 0) -ne $success) { throw "Unexpected helper status ($Case) $result $helperOutput" }
    $actual = Get-Tree $install
    if ($success) {
        # The staging folder is left out of the tree, so both sides are the release itself.
        if ($actual -cne $expected) { throw "The installed files are not the release's after $Case.`n$actual" }
        if ($kept -and $Case -ne 'held' -and !(Test-Path -LiteralPath (Join-Path $stage 'backup/Meridian.exe'))) { throw 'No previous executable.' }
        if ($Case -like 'own-*' -and !(Get-ChildItem -LiteralPath (Join-Path $stage 'backup') -Recurse -Filter 'mine.hmod')) {
            throw "The player's mod is gone after $Case."
        }
        if (Test-Path -LiteralPath (Join-Path $install 'recovered')) { throw "Rolled back after $Case." }
    } else {
        if ($actual -cne $expected) { throw "The old install changed after $Case. $helperOutput`n$actual" }
        $marker = Join-Path $install 'recovered'
        for ($i = 0; $i -lt 100 -and !(Test-Path -LiteralPath $marker); $i++) { Start-Sleep -Milliseconds 50 }
        if ([IO.File]::ReadAllText($marker) -ne '0.1.6') { throw "Did not restore the launcher after $Case." }
        # Failed for the case's own reason. Both PowerShells wrap and colour the message.
        $reason = switch -Wildcard ($Case) {
            'rollback' { 'first frame' }
            'wrong-version' { 'first frame' }
            'locked' { 'denied' }
            'running-*' { 'game is still running' }
            'manifest' { 'checklist changed' }
            'missing' { 'Missing staged files' }
            'tamper' { 'file has changed' }
            'extra' { 'file has changed' }
            default { 'unrecognized file' }
        }
        $said = "$helperOutput" -replace '\x1b\[[0-9;]*m|[\s|]'
        if (!$said.Contains(($reason -replace ' '))) { throw "Wrong point of failure after $Case. $helperOutput" }
    }
    if ((Test-Path -LiteralPath $stage) -ne $kept) { throw "Staging folder after $Case (kept: $kept)." }
    if ([IO.File]::ReadAllText($unrelated) -ne 'keep') { throw 'Unrelated data was changed.' }
    Write-Host "PASS $Case"
}

try {
    New-Item -ItemType Directory -Path $testRoot | Out-Null
    New-Fixture '0.1.6'
    New-Fixture '0.1.7'
    $cases = @('success', 'fresh', 'dropped', 'own-mod', 'own-engine-mod', 'rollback', 'wrong-version', 'unrecognized',
        'foreign-engine', 'foreign-mods', 'tamper', 'manifest', 'missing', 'extra')
    # Only Windows keeps a running program's file, or an open file's folder, from being touched.
    if ($onWindows) { $cases += 'held', 'locked', 'running-main', 'running-engine' }
    foreach ($case in $cases) {
        Check-Scenario $case
    }
} finally {
    if ([IO.Path]::GetDirectoryName($testRoot) -eq [IO.Path]::GetTempPath().TrimEnd('\','/')) {
        Remove-Item -LiteralPath $testRoot -Recurse -Force
    }
}
