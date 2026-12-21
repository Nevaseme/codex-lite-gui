# Publish only a verified Lite build. A failed replacement restores the previous directory.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Package)
$ErrorActionPreference='Stop'
$target=(Get-Item -LiteralPath "$PSScriptRoot/../target").FullName
$base=Join-Path $target 'Lite'
$current=Join-Path $base 'current'
$archive=Join-Path $base 'archive'
$stage=Join-Path $base '.incoming'
foreach($dir in $base,$archive,$current,$stage){
    if(Test-Path -LiteralPath $dir){
        $node=Get-Item -LiteralPath $dir -Force
        if(!$node.PSIsContainer -or $node.LinkType -or $node.FullName -ne $dir){throw "Unexpected directory: $dir"}
    }
}
$null=New-Item -ItemType Directory -Path $archive -Force
function Test-LiteBundle([string]$path){
    $manifest=Join-Path $path 'SHA256SUMS'
    $names=@('SHA256SUMS')
    foreach($line in Get-Content -LiteralPath $manifest){
        if($line -notmatch '^([0-9a-f]{64})  ([a-zA-Z0-9][a-zA-Z0-9._-]+)$'){throw 'Invalid SHA256SUMS'}
        $name=$Matches[2]
        $expected=$Matches[1]
        if($name -in $names){throw 'Duplicate entry'}
        $file=Get-Item -LiteralPath (Join-Path $path $name)
        if($file.PSIsContainer -or $file.LinkType -or (Get-FileHash -LiteralPath $file.FullName).Hash -ne $expected){throw "Bad file: $name"}
        $names+=$name
    }
    foreach($required in 'codex-lite-gui.exe','codex-session.exe'){
        if($required -notin $names){throw "Missing $required"}
    }
    foreach($entry in Get-ChildItem -LiteralPath $path -Force){
        if($entry.Name -notin $names -or $entry.LinkType){throw "Unmanaged file: $($entry.Name)"}
    }
}
$source=Get-Item -LiteralPath $Package
if(!$source.PSIsContainer -or $source.LinkType -or !$source.FullName.StartsWith(($target+'\'),[StringComparison]::OrdinalIgnoreCase)){throw 'Use a local staging folder under target'}
Test-LiteBundle $source.FullName
if(Test-Path -LiteralPath $current){
    Test-LiteBundle $current
    if((Get-FileHash -LiteralPath "$current/SHA256SUMS").Hash -eq (Get-FileHash -LiteralPath "$($source.FullName)/SHA256SUMS").Hash){
        Write-Host 'Already up to date';return
    }
    if(Get-Process -Name codex-lite-gui,codex-session,windows-background-lite -ErrorAction SilentlyContinue | Where-Object {$_.Path -and (Split-Path -Parent $_.Path) -eq $current}){
        throw 'Close this build before updating. No files were changed.'
    }
}
if(Test-Path -LiteralPath $stage){throw "Unfinished staging at $stage"}
$null=New-Item -ItemType Directory -Path $stage
Get-ChildItem -LiteralPath $source.FullName -File |Copy-Item -Destination $stage
Test-LiteBundle $stage
$before=$null
if(Test-Path -LiteralPath $current){
    $label='previous'
    if(Test-Path -LiteralPath "$current/VERSION"){
        $version=(Get-Content -LiteralPath "$current/VERSION" -Raw).Trim()
        if($version -match '^[0-9]+\.[0-9]+\.[0-9]+$'){$label="v$version"}
    }
    $before=Join-Path $archive $label
    if(Test-Path -LiteralPath $before){$before=Join-Path $archive "$label-$(Get-Date -Format 'yyyyMMdd-HHmmss')"}
    if(Test-Path -LiteralPath $before){throw "Existing backup: $before"}
    Move-Item -LiteralPath $current -Destination $before
}
try{
    Move-Item -LiteralPath $stage -Destination $current
}catch{
    if($before -and !(Test-Path -LiteralPath $current)){Move-Item -LiteralPath $before -Destination $current}
    throw
}
Write-Host "Ready: $current\codex-lite-gui.exe"
