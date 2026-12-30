param(
    [string]$Source, [string]$Install, [int]$ParentId,
    [string]$ChecksumsDigest, [string]$TargetVersion
)
$ErrorActionPreference = 'Stop'

function Assert-Ordinary([string]$Path, [bool]$IsDirectory) {
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.PSIsContainer -ne $IsDirectory -or
        ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Unexpected file type: $($item.Name)"
    }
}

# The hash came from the original process, not from a file next to the download.
# Verify the exact set and contents again after the old launcher has exited.
function Confirm-Package {
    $manifest = Join-Path $Source 'checksums.json'
    Assert-Ordinary $manifest $false
    Assert-Ordinary $files $true
    $bytes = [IO.File]::ReadAllBytes($manifest)
    $hash = [Security.Cryptography.SHA256]::Create()
    try { $digest = [BitConverter]::ToString($hash.ComputeHash($bytes)).Replace('-', '') }
    finally { $hash.Dispose() }
    if ($digest -ne $ChecksumsDigest) { throw 'The update checklist changed.' }

    $expected = @{}
    $checksums = [Text.Encoding]::UTF8.GetString($bytes) | ConvertFrom-Json
    foreach ($entry in $checksums.PSObject.Properties) { $expected[$entry.Name] = $entry.Value }
    foreach ($name in @('Meridian.exe','horizon-wasm-std.wasm','LICENSE','THIRD_PARTY_NOTICES.md','README.txt','exporters/manifest.json')) {
        if (!$expected.ContainsKey($name)) { throw "Missing package file: $name" }
    }
    foreach ($item in Get-ChildItem -LiteralPath $files -Recurse -Force) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Staged link.' }
        if ($item.PSIsContainer) { continue }
        $name = $item.FullName.Substring($files.Length + 1).Replace('\','/')
        if (!$expected.ContainsKey($name) -or
            (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash -ne $expected[$name]) {
            throw "The staged file has changed: $name"
        }
        $expected.Remove($name)
    }
    if ($expected.Count) { throw 'Missing staged files.' }
}

function Start-Launcher([bool]$Recovering) {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $exe
    $start.WorkingDirectory = $Install
    $start.UseShellExecute = $false
    $start.EnvironmentVariables.Remove('MERIDIAN_UPDATE_ID')
    $start.EnvironmentVariables.Remove('MERIDIAN_UPDATE_ROLLED_BACK')
    if ($Recovering) { $start.EnvironmentVariables['MERIDIAN_UPDATE_ROLLED_BACK'] = '1' }
    else { $start.EnvironmentVariables['MERIDIAN_UPDATE_ID'] = $updateId }
    return [Diagnostics.Process]::Start($start)
}

function Wait-ForLauncher($Child) {
    $receipt = Join-Path $Source "ready-$($Child.Id)"
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        if ([IO.File]::Exists($receipt)) {
            try {
                if ([IO.File]::ReadAllText($receipt) -ceq $TargetVersion) { return }
            } catch [IO.IOException] { } # The launcher may still be writing the receipt.
        }
        if ($Child.HasExited) { throw 'The new launcher closed before displaying its first frame.' }
        Start-Sleep -Milliseconds 150
    } while ($clock.Elapsed.TotalSeconds -lt 120)
    throw 'The new launcher did not acknowledge startup.'
}

try {
    $Source = [IO.Path]::GetFullPath($Source)
    $Install = [IO.Path]::GetFullPath($Install)
    if ([IO.Path]::GetDirectoryName($Source) -ne $Install -or
        [IO.Path]::GetFileName($Source) -notmatch '^meridian-update-([a-f0-9]{32})$') {
        throw 'Invalid staging directory.'
    }
    $updateId = $Matches[1]
    if ($TargetVersion -notmatch '^[0-9]+\.[0-9]+\.[0-9]+$' -or
        $ChecksumsDigest -notmatch '^[a-f0-9]{64}$') { throw 'Invalid update metadata.' }
    $parentProcess = Get-Process -Id $ParentId -ErrorAction SilentlyContinue
    if ($parentProcess -and !$parentProcess.WaitForExit(120000)) { throw 'Launcher still running.' }
    $exe = Join-Path $Install 'Meridian.exe'
    $files = Join-Path $Source 'files'
    $newExe = Join-Path $files 'Meridian.exe'
    $backup = Join-Path $Source 'backup'
    $savedExe = Join-Path $backup 'Meridian.exe'
    Assert-Ordinary $Source $true
    Assert-Ordinary $exe $false
    $names = @('horizon-wasm-std.wasm','LICENSE','THIRD_PARTY_NOTICES.md','README.txt','exporters')
    $moved = [System.Collections.Generic.List[string]]::new()
    $installed = [System.Collections.Generic.List[string]]::new()
    $exeReplaced = $false
    $child = $null
    try {
        Confirm-Package
        # Never move a user's directory just because its name is "exporters".
        foreach ($name in $names) {
            $to = Join-Path $Install $name
            if (!(Test-Path -LiteralPath $to)) { continue }
            Assert-Ordinary $to ($name -eq 'exporters')
            if ($name -eq 'exporters') {
                Assert-Ordinary (Join-Path $to 'manifest.json') $false
                foreach ($item in Get-ChildItem -LiteralPath $to -Recurse -Force) {
                    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Linked exporter.' }
                    $relative = $item.FullName.Substring($to.Length + 1).Replace('\','/')
                    if (!$item.PSIsContainer -and $relative -notmatch '^(manifest\.json|(server|client)(\.log|/dev/horizonlab/parity/[a-z0-9_$]+\.class))$') {
                        throw 'Existing exporters contain an unrecognized file.'
                    }
                }
            }
        }
        New-Item -ItemType Directory -Path $backup | Out-Null
        foreach ($name in $names) {
            $to = Join-Path $Install $name
            if (Test-Path -LiteralPath $to) {
                Move-Item -LiteralPath $to -Destination (Join-Path $backup $name)
                $moved.Add($name)
            }
            Move-Item -LiteralPath (Join-Path $files $name) -Destination $to
            $installed.Add($name)
        }
        [IO.File]::Replace($newExe, $exe, $savedExe)
        $exeReplaced = $true
        $child = Start-Launcher $false
        Wait-ForLauncher $child
    } catch {
        $failure = $_
        if ($child -and !$child.HasExited) {
            # Do not kill a user session or swap the files under a running process.
            $null = $child.CloseMainWindow()
            if (!$child.WaitForExit(10000)) { throw 'Launcher still running. Previous files are in backup.' }
        }
        if ($exeReplaced) { [IO.File]::Replace($savedExe, $exe, $newExe) }
        foreach ($name in $installed) {
            Move-Item -LiteralPath (Join-Path $Install $name) -Destination (Join-Path $files $name)
        }
        foreach ($name in $moved) {
            Move-Item -LiteralPath (Join-Path $backup $name) -Destination (Join-Path $Install $name)
        }
        $null = Start-Launcher $true
        throw $failure
    }
} catch {
    Write-Error $_ -ErrorAction Continue
    exit 1
}
