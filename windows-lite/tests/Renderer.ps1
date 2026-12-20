# Use gpui_windows' actual release shaders and dependency hashes, even when a dev build also exists.
[CmdletBinding()]
param([switch]$BuildOnly)
$ErrorActionPreference='Stop'
Set-Location -LiteralPath "$PSScriptRoot/../.."
$release=(Resolve-Path target/x86_64-pc-windows-msvc/release).Path
$deps=Join-Path $release 'deps'
$entry='gpui_windows-*/lib-gpui_windows.json'
$manifest=Get-ChildItem "$release/.fingerprint/$entry"|Sort-Object LastWriteTime -Descending|
    Where-Object { (Get-Content $_.FullName -Raw|ConvertFrom-Json -AsHashtable).features -match 'test-support' }|
    Select-Object -First 1
if(!$manifest){throw 'Compile the GPUI test-support libraries first.'}
$entry=$manifest.Directory.Name+'/'+$manifest.Name
$shaders=Get-ChildItem "$release/build/gpui_windows-*/out/shaders_bytes.rs"|Sort-Object LastWriteTime -Descending|Select-Object -First 1
$env:CARGO_MANIFEST_DIR=(Resolve-Path vendor/gpui_windows).Path
$env:CARGO_PKG_VERSION='0.1.0'
if (!$manifest -or !$shaders -or $shaders.LastWriteTimeUtc -lt (Get-Item "$env:CARGO_MANIFEST_DIR/src/shaders.hlsl").LastWriteTimeUtc) {
    throw 'Build the release with the updated Direct3D shaders first.'
}
$env:OUT_DIR=$shaders.DirectoryName
. "$PSScriptRoot/ReleaseLibrary.ps1"
$flags=@('--test','--edition=2024','--target','x86_64-pc-windows-msvc','-C','debug-assertions=no','-L',"dependency=$deps",'-L',"dependency=$PWD\target\release\deps")
foreach($item in (Get-Content $manifest.FullName -Raw|ConvertFrom-Json -AsHashtable).deps){
    if($item[1] -eq 'build_script_build'){continue}
    $lib=Get-LiteReleaseLibrary $deps $item[1] $entry
    $flags+=@('--extern',"$($item[1])=$($lib.FullName)")
}
foreach($dir in Get-ChildItem "$release/build/*/out" -Directory){
    if(Get-ChildItem $dir.FullName -Filter '*.lib'){$flags+=@('-L',"native=$($dir.FullName)")}
}
& rustc @flags vendor/gpui_windows/src/gpui_windows.rs -o target/path-probe.exe
if($LASTEXITCODE){throw 'Renderer probe build failed'}
if(!$BuildOnly){
    & ./target/path-probe.exe directx_renderer::path_tests --test-threads=1 --nocapture
    if($LASTEXITCODE){throw 'Direct3D regression'}
}
