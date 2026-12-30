# Build-only helpers; dot-sourcing does not invoke tools or change the environment.
function Get-MeridianProfileLinkGate([bool]$Release, [string]$OptIn) {
    if ($OptIn -ceq '1') {
        if (!$Release) { throw 'MERIDIAN_PROFILE_LINKS_VERIFIED=1 requires a regular -Release build.' }
        return $true
    }
    if ($OptIn -cnotin @('', '0')) { throw 'MERIDIAN_PROFILE_LINKS_VERIFIED must be unset, 0, or 1.' }
    return $false
}

function Assert-MeridianProfileLinkNative([string[]]$SymbolRows, [bool]$Enabled) {
    if (!($SymbolRows -match "^\s*Symbol table '\.dynsym' contains \d+ entries:")) {
        throw 'Could not inspect libmeridian.so dynamic exports for the profile-link build gate.'
    }
    $markers = @($SymbolRows -cmatch '\smeridian_profile_links_build_v1(?:@[^ ]*)?(?:\s|$)')
    if (!$Enabled -and $markers.Count -ne 0) {
        throw 'Refusing a link-enabled library without regular -Release and MERIDIAN_PROFILE_LINKS_VERIFIED=1.'
    }
    if ($Enabled -and ($markers.Count -ne 1 -or
        $markers[0] -cnotmatch '^\s*\d+:\s+[0-9a-fA-F]+\s+\d+\s+FUNC\s+GLOBAL\s+DEFAULT\s+[1-9]\d*\s+meridian_profile_links_build_v1\s*$')) {
        throw 'Missing defined profile-link export: rebuild regular Android libmeridian.so with both MERIDIAN_RELEASE=1 and MERIDIAN_PROFILE_LINKS_VERIFIED=1.'
    }
}

function Add-MeridianProfileLinkFilter([xml]$Manifest, [bool]$Enabled, [string]$FilterPath) {
    $android = 'http://schemas.android.com/apk/res/android'
    $ns = [System.Xml.XmlNamespaceManager]::new($Manifest.NameTable)
    $ns.AddNamespace('android', $android)
    # The base must never already claim web routes, including in release without opt-in.
    if ($Manifest.SelectSingleNode("//intent-filter[@android:autoVerify or category[@android:name='android.intent.category.BROWSABLE'] or data[@android:scheme='http' or @android:scheme='https']]", $ns)) {
        throw 'The base Android manifest unexpectedly contains a web intent filter.'
    }
    if (!$Enabled) { return }

    $apps = $Manifest.SelectNodes('/manifest/application')
    $activities = $Manifest.SelectNodes("/manifest/application/activity[@android:name='io.github.u10yukine.meridian.MeridianActivity']", $ns)
    if ($Manifest.DocumentElement.GetAttribute('package') -cne 'io.github.u10yukine.meridian' -or
        $apps.Count -ne 1 -or $apps[0].GetAttribute('debuggable', $android) -cne 'false' -or
        $activities.Count -ne 1 -or $activities[0].GetAttribute('exported', $android) -cne 'true') {
        throw 'Profile links require the unambiguous, non-debug production MeridianActivity.'
    }

    $fragment = [System.Xml.XmlDocument]::new()
    $fragment.XmlResolver = $null
    $fragment.Load($FilterPath)
    $filter = $fragment.DocumentElement
    $attributes = @($filter.Attributes | Where-Object { $_.NamespaceURI -cne 'http://www.w3.org/2000/xmlns/' })
    if ($fragment.DocumentType -or $filter.Name -cne 'intent-filter' -or $attributes.Count -ne 1 -or
        $filter.GetAttribute('autoVerify', $android) -cne 'true') { throw 'Unexpected profile-link filter root.' }

    $expected = @{
        action = @('android.intent.action.VIEW')
        category = @('android.intent.category.DEFAULT', 'android.intent.category.BROWSABLE')
    }
    $elements = @($filter.ChildNodes | Where-Object NodeType -eq Element)
    if ($elements.Count -ne 4) { throw 'Unexpected profile-link filter children.' }
    foreach ($tag in $expected.Keys) {
        $nodes = @($elements | Where-Object { $_.LocalName -ceq $tag -and $_.NamespaceURI -ceq '' })
        $names = @($nodes | ForEach-Object {
            if ($_.Attributes.Count -ne 1 -or $_.HasChildNodes) { throw 'Unexpected profile-link action or category.' }
            $_.GetAttribute('name', $android)
        })
        if ($names.Count -ne $expected[$tag].Count -or @($expected[$tag] | Where-Object { $_ -cnotin $names }).Count -ne 0) {
            throw 'Unexpected profile-link action or category.'
        }
    }
    $data = @($elements | Where-Object { $_.LocalName -ceq 'data' -and $_.NamespaceURI -ceq '' })
    if ($data.Count -ne 1 -or $data[0].HasChildNodes -or $data[0].Attributes.Count -ne 3 -or
        $data[0].GetAttribute('scheme', $android) -cne 'https' -or
        $data[0].GetAttribute('host', $android) -cne 'playmeridian.dev' -or
        $data[0].GetAttribute('pathPrefix', $android) -cne '/share/p/') {
        throw 'Profile App Links must claim only https://playmeridian.dev/share/p/.'
    }
    $null = $activities[0].AppendChild($Manifest.ImportNode($filter, $true))
}
