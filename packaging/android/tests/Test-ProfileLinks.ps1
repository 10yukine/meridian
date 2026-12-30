# Requires PowerShell 7.4. Does not compile, package or sign an APK.
$ErrorActionPreference = 'Stop'
$androidDir = Split-Path $PSScriptRoot
. (Join-Path $androidDir 'ProfileLinks.ps1')
$android = 'http://schemas.android.com/apk/res/android'
$filterPath = Join-Path $androidDir 'ProfileLinks.intent-filter.xml'
$raw = Get-Content (Join-Path $androidDir 'AndroidManifest.xml') -Raw
function Assert-True([bool]$Condition, [string]$Label) {
    if (!$Condition) { throw "Assertion failed: $Label" }
}
function Assert-Throws([scriptblock]$Operation, [string]$Label) {
    try { & $Operation | Out-Null } catch { return }
    throw "Expected rejection: $Label"
}
Assert-True (!(Get-MeridianProfileLinkGate $false $null)) 'default dev gate off'
Assert-True (!(Get-MeridianProfileLinkGate $true '0')) 'explicit release gate off'
Assert-True (Get-MeridianProfileLinkGate $true '1') 'release opt-in'
Assert-Throws { Get-MeridianProfileLinkGate $false '1' } 'gate cannot enable dev'
Assert-Throws { Get-MeridianProfileLinkGate $true 'true' } 'only exact 1'
$header = "Symbol table '.dynsym' contains 2 entries:"
$found = '   1: 0000000000000260 8 FUNC GLOBAL DEFAULT 4 meridian_profile_links_build_v1'
Assert-MeridianProfileLinkNative @($header) $false
Assert-MeridianProfileLinkNative @($header, $found) $true
Assert-Throws { Assert-MeridianProfileLinkNative @($header, $found) $false } 'marked native with gate off'
Assert-Throws { Assert-MeridianProfileLinkNative @($header) $true } 'unmarked native with gate on'
Assert-Throws { Assert-MeridianProfileLinkNative @($header, ($found -replace 'DEFAULT 4', 'DEFAULT UND')) $true } 'undefined marker'
Assert-Throws { Assert-MeridianProfileLinkNative @($header, $found, $found) $true } 'duplicate dynamic marker'
Assert-Throws { Assert-MeridianProfileLinkNative @($found) $true } 'absent dynamic table'

$dev = [xml]$raw
$base = $dev.OuterXml
Add-MeridianProfileLinkFilter $dev $false $filterPath
Assert-True ($dev.OuterXml -ceq $base) 'dev manifest byte-equivalent DOM'
Assert-Throws { Add-MeridianProfileLinkFilter $dev $true $filterPath } 'dev package'
$prod = [xml]$raw
$prod.DocumentElement.SetAttribute('package', 'io.github.u10yukine.meridian')
$null = $prod.manifest.application.SetAttribute('debuggable', $android, 'false')
$prodBase = $prod.OuterXml
Add-MeridianProfileLinkFilter $prod $false $filterPath
Assert-True ($prod.OuterXml -ceq $prodBase) 'release without flag preserves manifest'
Add-MeridianProfileLinkFilter $prod $true $filterPath
$ns = [System.Xml.XmlNamespaceManager]::new($prod.NameTable)
$ns.AddNamespace('a', $android)
$xpath = '/manifest/application/activity/intent-filter[@a:autoVerify="true"]/data'
$urls = $prod.SelectNodes($xpath, $ns)
Assert-True ($urls.Count -eq 1) 'exactly one verified link route'
Assert-True ($urls[0].GetAttribute('host', $android) -ceq 'playmeridian.dev') 'canonical no-www host'
Assert-True ($urls[0].GetAttribute('scheme', $android) -ceq 'https') 'no HTTP'
Assert-True ($urls[0].GetAttribute('pathPrefix', $android) -ceq '/share/p/') 'only profile path'
Assert-True ($prod.SelectNodes('/manifest/application/activity/intent-filter/data[@a:scheme="content"]', $ns).Count -eq 2) 'file import filters unchanged'
Assert-Throws { Add-MeridianProfileLinkFilter $prod $true $filterPath } 'existing browser claim'
Assert-Throws { Add-MeridianProfileLinkFilter $prod $false $filterPath } 'base browser claim with gate off'

$badPath = New-TemporaryFile
try {
    $fragment = Get-Content $filterPath -Raw
    foreach ($change in @(
        @('playmeridian.dev', 'www.playmeridian.dev'),
        @('https"', 'http"'),
        @('/share/p/', '/share/'),
        @('android:pathPrefix=', 'android:path='),
        @('android:host="playmeridian.dev"', 'android:host="playmeridian.dev" android:port="443"')
    )) {
        [IO.File]::WriteAllText($badPath.FullName, $fragment.Replace($change[0], $change[1]))
        Assert-Throws { Add-MeridianProfileLinkFilter ([xml]$prodBase) $true $badPath.FullName } 'unexpected fragment scope'
    }
} finally { Remove-Item -LiteralPath $badPath.FullName }
'Profile link packaging gate/scope checks passed.'
