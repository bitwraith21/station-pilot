param(
 [Parameter(Mandatory=$true)][string]$WixDir,
 [string]$Destination = "$PSScriptRoot/dist"
)
$ErrorActionPreference = 'Stop'
$source = (Resolve-Path "$PSScriptRoot/..").Path
$wix = (Resolve-Path $WixDir).Path
$dest = (New-Item -ItemType Directory -Force -Path $Destination).FullName
Push-Location $PSScriptRoot
try {
    cargo build --locked --release
    if ($LASTEXITCODE) {throw 'Build failed'}
    $target = (rustc -vV | Select-String '^host: ').Line.Substring(6)
    if ($target -notmatch '^x86_64-pc-windows-') {throw 'Use an x64 Windows host'}
    $metadata = cargo metadata --locked --format-version 1 --filter-platform $target | ConvertFrom-Json
    if ($LASTEXITCODE) {throw 'Dependency lookup failed'}
    $build = Join-Path $metadata.target_directory release
    $notices = [Text.StringBuilder]::new()
    foreach ($dep in ($metadata.packages | Sort-Object name,version)) {
        if (!$dep.source) {continue}
        [void]$notices.AppendLine("=== $($dep.name) $($dep.version) [$($dep.license)] ===")
        foreach ($notice in (Get-ChildItem (Split-Path $dep.manifest_path) -File | Where-Object Name -Match '^(LICENSE|COPYING|NOTICE)([._-]|$)')) {
            [void]$notices.AppendLine([IO.File]::ReadAllText($notice.FullName))
        }
    }
    [IO.File]::WriteAllText("$build/ThirdPartyNotices.txt",$notices.ToString())
    & "$wix/candle.exe" -nologo -arch x64 "-dSource=$source" "-dBundle=$build" -out "$build/Native.wixobj" Native.wxs
    if ($LASTEXITCODE) {throw 'WiX compilation failed'}
    & "$wix/light.exe" -nologo -spdb -sval -ext "$wix/WixUIExtension.dll" -out "$dest/Station-Pilot-0.5.0-Windows-x64.msi" "$build/Native.wixobj"
    if ($LASTEXITCODE) {throw 'WiX packaging failed'}
} finally { Pop-Location }

