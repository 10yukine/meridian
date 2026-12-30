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

# A rename, all or nothing: Move-Item can leave a folder half moved.
function Move-Whole([string]$From, [string]$To) {
    if ([IO.Directory]::Exists($From)) { [IO.Directory]::Move($From, $To) } else { [IO.File]::Move($From, $To) }
}

# Games are processes of their own and can outlive the launcher. Windows refuses write access
# to a running program's file. The wait covers a game or a virus scan that is just ending.
function Assert-NotRunning {
    $programs = @($exe)
    $engines = Join-Path $Install 'engines'
    if (Test-Path -LiteralPath $engines) {
        foreach ($engine in Get-ChildItem -LiteralPath $engines -Directory -Force) {
            $program = Join-Path $engine.FullName 'Meridian.exe'
            if (Test-Path -LiteralPath $program -PathType Leaf) { $programs += $program }
        }
    }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    foreach ($program in $programs) {
        while ($true) {
            try { [IO.File]::Open($program, 'Open', 'ReadWrite', 'ReadWrite,Delete').Dispose(); break }
            catch [IO.IOException] {
                if ($clock.Elapsed.TotalSeconds -ge 10) { throw 'A game is still running.' }
                Start-Sleep -Milliseconds 200
            }
        }
    }
}

# A mod in the backup under a name the release doesn't bring may be the player's own.
function Test-OwnMod {
    $mods = {
        param($Root)
        foreach ($folder in 'builtin-mods','engines') {
            $path = Join-Path $Root $folder
            if (Test-Path -LiteralPath $path) {
                Get-ChildItem -LiteralPath $path -Recurse -Force -File -Filter '*.hmod' | ForEach-Object Name
            }
        }
    }
    $brought = @(& $mods $Install)
    return [bool]@(& $mods $backup | Where-Object { $_ -notin $brought }).Count
}

# The staging folder, this script included, is spent. One that can't be removed just stays.
# .NET's delete, unlike Remove-Item in 5.1, never follows a link out of the folder.
function Remove-Staging {
    foreach ($attempt in 1..10) {
        try { [IO.Directory]::Delete($Source, $true); return } catch { Start-Sleep -Milliseconds 200 }
    }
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
    # The folders are replaced whole, so what a release no longer brings is gone.
    $folders = @('exporters','builtin-mods','engines')
    $names = @('horizon-wasm-std.wasm','LICENSE','THIRD_PARTY_NOTICES.md','README.txt') + $folders
    # What Meridian puts into those folders: package_path in desktop.rs.
    $carried = '(exporters/(manifest\.json|(server|client)(\.log|/dev/horizonlab/parity/[a-z0-9_$]+\.class))|builtin-mods/[a-z0-9_-]+\.hmod)'
    $ours = "^($carried|engines/[0-9]+(\.[0-9]+)*/(Meridian\.exe|horizon-wasm-std\.wasm|$carried))`$"
    $moved = [System.Collections.Generic.List[string]]::new()
    $installed = [System.Collections.Generic.List[string]]::new()
    $exeReplaced = $false
    $child = $null
    try {
        Confirm-Package
        # Never move a user's directory just because it has one of these names.
        foreach ($name in $names) {
            $to = Join-Path $Install $name
            if (!(Test-Path -LiteralPath $to)) { continue }
            Assert-Ordinary $to ($name -in $folders)
            if ($name -notin $folders) { continue }
            if ($name -eq 'exporters') { Assert-Ordinary (Join-Path $to 'manifest.json') $false }
            foreach ($item in Get-ChildItem -LiteralPath $to -Recurse -Force) {
                if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Linked file in $name." }
                $relative = "$name/" + $item.FullName.Substring($to.Length + 1).Replace('\','/')
                if (!$item.PSIsContainer -and $relative -notmatch $ours) {
                    throw "Existing $name contains an unrecognized file."
                }
            }
        }
        Assert-NotRunning
        New-Item -ItemType Directory -Path $backup | Out-Null
        foreach ($name in $names) {
            $to = Join-Path $Install $name
            $new = Join-Path $files $name
            if (Test-Path -LiteralPath $to) {
                Move-Whole $to (Join-Path $backup $name)
                $moved.Add($name)
            }
            if (Test-Path -LiteralPath $new) {
                Move-Whole $new $to
                $installed.Add($name)
            }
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
        # A replacement that fails halfway leaves the old program only under its backup name.
        elseif (![IO.File]::Exists($exe)) { Move-Whole $savedExe $exe }
        foreach ($name in $installed) {
            Move-Whole (Join-Path $Install $name) (Join-Path $files $name)
        }
        foreach ($name in $moved) {
            Move-Whole (Join-Path $backup $name) (Join-Path $Install $name)
        }
        Remove-Staging
        $null = Start-Launcher $true
        throw $failure
    }
    # The update is in: nothing from here on may fail it.
    try { if (!(Test-OwnMod)) { Remove-Staging } } catch { }
} catch {
    Write-Error $_ -ErrorAction Continue
    exit 1
}
