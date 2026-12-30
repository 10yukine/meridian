# Requires ELF64 little-endian AArch64 shared objects from the Android NDK.
function Assert-MeridianCxxRuntimeUnchanged {
    param([string]$Original, [string]$Stripped, [string]$Readelf)
    $before = [IO.File]::ReadAllBytes($Original)
    $after = [IO.File]::ReadAllBytes($Stripped)
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        foreach ($elf in @($before, $after)) {
            if ($elf.Length -lt 64 -or [BitConverter]::ToUInt32($elf, 0) -ne 0x464c457f -or
                $elf[4] -ne 2 -or $elf[5] -ne 1 -or
                [BitConverter]::ToUInt16($elf, 16) -ne 3 -or
                [BitConverter]::ToUInt16($elf, 18) -ne 183 -or
                [BitConverter]::ToUInt16($elf, 52) -ne 64 -or
                [BitConverter]::ToUInt16($elf, 54) -ne 56) {
                throw 'Expected a little-endian ELF64 AArch64 shared library.'
            }
            # Ignore only section-table metadata; no program header or segment may change.
            [Array]::Clear($elf, 40, 8) # e_shoff
            [Array]::Clear($elf, 58, 6) # e_shentsize, e_shnum, e_shstrndx
        }
        if ([Convert]::ToHexString($sha.ComputeHash($before, 0, 64)) -cne
            [Convert]::ToHexString($sha.ComputeHash($after, 0, 64))) {
            throw 'NDK runtime ELF header changed during debug stripping.'
        }
        $phoff = [BitConverter]::ToUInt64($before, 32)
        $phnum = [BitConverter]::ToUInt16($before, 56)
        $phsize = $phnum * 56
        $limit = [Math]::Min($before.Length, $after.Length)
        if ($phnum -eq 0 -or $phoff -gt $limit -or $phsize -gt ($limit - $phoff)) {
            throw 'NDK runtime program header table is missing or out of range.'
        }
        if ([Convert]::ToHexString($sha.ComputeHash($before, [int]$phoff, $phsize)) -cne
            [Convert]::ToHexString($sha.ComputeHash($after, [int]$phoff, $phsize))) {
            throw 'NDK runtime program headers changed during debug stripping.'
        }
        $loads = 0
        for ($i = 0; $i -lt $phnum; $i++) {
            $p = [int]$phoff + $i * 56
            if ([BitConverter]::ToUInt32($before, $p) -eq 1) { $loads++ }
            $offset = [BitConverter]::ToUInt64($before, $p + 8)
            $size = [BitConverter]::ToUInt64($before, $p + 32)
            if ($size -eq 0) { continue }
            if ($offset -gt $limit -or $size -gt ($limit - $offset)) {
                throw 'NDK runtime segment is outside the file.'
            }
            if ([Convert]::ToHexString($sha.ComputeHash($before, [int]$offset, [int]$size)) -cne
                [Convert]::ToHexString($sha.ComputeHash($after, [int]$offset, [int]$size))) {
                throw "NDK runtime segment $i changed during debug stripping."
            }
        }
        if ($loads -eq 0) { throw 'NDK runtime has no loadable segments.' }
    } finally { $sha.Dispose() }

    $beforeExports = @(& $Readelf --dyn-syms --wide $Original)
    if ($LASTEXITCODE -ne 0 -or !$beforeExports) { throw 'Could not inspect original NDK runtime dynamic symbols.' }
    $afterExports = @(& $Readelf --dyn-syms --wide $Stripped)
    if ($LASTEXITCODE -ne 0 -or ($beforeExports -join "`n") -cne ($afterExports -join "`n")) {
        throw 'NDK runtime dynamic symbols changed during debug stripping.'
    }
}

function Copy-MeridianReleaseCxxRuntime {
    param([string]$Original, [string]$Stage, [string]$Strip, [string]$Readelf)
    $staged = Join-Path $Stage 'libc++_shared.so'
    & $Strip --strip-debug -o $staged $Original
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $staged -PathType Leaf)) {
        throw 'llvm-strip could not stage the NDK runtime.'
    }
    Assert-MeridianCxxRuntimeUnchanged -Original $Original -Stripped $staged -Readelf $Readelf
    $staged
}
