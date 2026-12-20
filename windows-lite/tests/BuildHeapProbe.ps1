# Diagnostic only. Instrument the actual entry point and keep release builds untouched.
[CmdletBinding()]
param([switch]$Stacks, [string]$Broker='windows-lite/target/release/codex-session.exe')
$ErrorActionPreference='Stop'
Set-Location -LiteralPath "$PSScriptRoot/../.."
$src=Get-Content -LiteralPath crates/app/src/main.rs -Raw
$src=$src.Replace('let application = gpui_platform::application()', 'profile::mark("start"); let application = gpui_platform::application()')
$src=$src.Replace('application.run(move |cx| {','application.run(move |cx| { profile::mark("platform");')
$src=$src.Replace('app::init(cx);','profile::mark("fonts"); app::init(cx); profile::mark("init");')
$src=$src.Replace('if let Some(link) = argv_link {','profile::mark("window"); std::thread::spawn(||{ for _ in 0..10{std::thread::sleep(std::time::Duration::from_secs(2));profile::mark("live");} }); if let Some(link) = argv_link {')
$src+=[Environment]::NewLine+(Get-Content -LiteralPath "$PSScriptRoot/native/heap_probe.rs" -Raw)
$temp=Join-Path $PWD 'target/lite_heap_probe.rs'
Set-Content -LiteralPath $temp -Value $src -Encoding utf8NoBOM
$dest=New-Item -Type Directory -Path target/heap-probe-release -Force
$target=Join-Path $PWD 'target/x86_64-pc-windows-msvc/release'
$deps=Join-Path $target 'deps'
. "$PSScriptRoot/ReleaseLibrary.ps1"
$flags=@('--edition=2024','--target','x86_64-pc-windows-msvc','-O','-L',"dependency=$deps",'-L',"dependency=$PWD\target\release\deps")
foreach($name in 'app','gpui','gpui_platform','theme','ui','anyhow','async_channel','ureq','http_client','url','bridge'){
    $lib=Get-LiteReleaseLibrary $deps $name
    $flags+=@('--extern',"$name=$($lib.FullName)")
}
foreach($dir in (Get-ChildItem -Path "$target\build\*\out" -Directory)){
    if(Get-ChildItem $dir.FullName -Filter '*.lib'){$flags+=@('-L',"native=$($dir.FullName)")}
}
if ($Stacks){$flags+=@('--cfg','trace_allocations')}
& rustc @flags $temp -o "$dest/codex-lite-gui.exe"
if($LASTEXITCODE){throw 'Probe build failed'}
Copy-Item -LiteralPath $Broker -Destination $dest
