param(
 [Parameter(Mandatory=$true)][string]$WixDir,
 [string]$Destination = "$PSScriptRoot/dist",
 [ValidateSet('x64','arm64')][string]$Architecture = 'x64'
)
$ErrorActionPreference = 'Stop'
$source = (Resolve-Path "$PSScriptRoot/..").Path
$wix = (Resolve-Path $WixDir).Path
$dest = (New-Item -ItemType Directory -Force -Path $Destination).FullName
Push-Location $PSScriptRoot
try {
    $hostTarget = (rustc -vV | Select-String '^host: ').Line.Substring(6)
    $target = $hostTarget
    $buildArgs = @()
    if ($Architecture -eq 'arm64' -and $hostTarget -notlike 'aarch64-pc-windows-*') {
        if ($hostTarget -like '*-msvc') {
            $target = 'aarch64-pc-windows-msvc'
        } else {
            $target = 'aarch64-pc-windows-gnullvm'
        }
        $buildArgs = @('--target', $target)
    } elseif ($Architecture -eq 'x64' -and $hostTarget -notlike 'x86_64-pc-windows-*') {
        throw 'Use an x64 Windows Rust host for this target, or select -Architecture arm64'
    }
    cargo build --locked --release @buildArgs
    if ($LASTEXITCODE) {throw 'Build failed'}
    $metadata = cargo metadata --locked --format-version 1 --filter-platform $target | ConvertFrom-Json
    if ($LASTEXITCODE) {throw 'Dependency lookup failed'}
    $build = $metadata.target_directory
    if ($buildArgs.Count) { $build = Join-Path $build $target }
    $build = Join-Path $build release
    $exe = [IO.File]::ReadAllBytes((Join-Path $build 'station-pilot-native.exe'))
    $machine = [BitConverter]::ToUInt16($exe, [BitConverter]::ToInt32($exe, 60) + 4)
    $expected = if ($Architecture -eq 'arm64') { 0xaa64 } else { 0x8664 }
    if ($machine -ne $expected) {throw 'Executable architecture does not match MSI'}
    $notices = [Text.StringBuilder]::new()
    foreach ($dep in ($metadata.packages | Sort-Object name,version)) {
        if (!$dep.source) {continue}
        [void]$notices.AppendLine("=== $($dep.name) $($dep.version) [$($dep.license)] ===")
        foreach ($notice in (Get-ChildItem (Split-Path $dep.manifest_path) -File | Where-Object Name -Match '^(LICENSE|COPYING|NOTICE)([._-]|$)')) {
            [void]$notices.AppendLine([IO.File]::ReadAllText($notice.FullName))
        }
    }
    [IO.File]::WriteAllText("$build/ThirdPartyNotices.txt",$notices.ToString())
    & "$wix/candle.exe" -nologo -arch $Architecture "-dSource=$source" "-dBundle=$build" -out "$build/Native.wixobj" Native.wxs
    if ($LASTEXITCODE) {throw 'WiX compilation failed'}
    & "$wix/light.exe" -nologo -spdb -sval -ext "$wix/WixUIExtension.dll" -out "$dest/Station-Pilot-0.5.0-Windows-$Architecture.msi" "$build/Native.wixobj"
    if ($LASTEXITCODE) {throw 'WiX packaging failed'}
} finally { Pop-Location }

