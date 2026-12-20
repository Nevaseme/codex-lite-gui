# Use cached release dependencies. No Office or Codex instance required.
$ErrorActionPreference = 'Stop'
$root=(Resolve-Path "$PSScriptRoot\..\..").Path
$deps=(Resolve-Path "$root\target\x86_64-pc-windows-msvc\release\deps").Path
$flags=@('--edition=2024','--target','x86_64-pc-windows-msvc','-L',"dependency=$deps",'-L',"dependency=$root\target\release\deps")
foreach($library in 'anyhow','flate2','crc32fast','roxmltree','windows','image'){
    $f=Get-ChildItem -LiteralPath $deps -Filter "lib$library-*.rlib" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if(!$f){throw 'Build the release app first'}
    $flags+=@('--extern',"$library=$($f.FullName)")
}
$probe=Join-Path $root 'target\preview-windows.exe'
& rustc @flags --test "$PSScriptRoot\native\preview_probe.rs" -o $probe
if($LASTEXITCODE){throw 'Preview probe failed to build'}
& $probe
if($LASTEXITCODE){throw 'Preview probe failed'}
