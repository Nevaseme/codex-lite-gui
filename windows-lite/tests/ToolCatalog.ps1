# Extract the product's pure schema constructors for the Windows release under test.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$OutputDirectory)
$ErrorActionPreference='Stop'
$root=(Resolve-Path "$PSScriptRoot/../..").Path
$deps=Join-Path $root 'target/x86_64-pc-windows-msvc/release/deps'
$src=Join-Path $root 'crates/app/src'
$folder=New-Item -ItemType Directory -Path $OutputDirectory -Force
$code=foreach($block in @(
    @('terminal','const READ_THREAD_TERMINAL','fn tool_failure'),
    @('office_live','const FIELDS','struct Edit'),
    @('windows_tools','const NAME:', 'const SWITCH:'),
    @('browser','const NAMESPACE:', '#[derive(Debug)]')
)) {
    $s=Get-Content -LiteralPath "$src/$($block[0]).rs" -Raw
    $a=$s.IndexOf($block[1])
    $b=$s.IndexOf($block[2],$a)
    if($a -lt 0 -or $b -le $a){throw 'Schema source changed'}
    "mod $($block[0]) { use serde_json::{Value,json}; $($s.Substring($a,$b-$a)) }"
}
$code+='fn main(){println!("{}",serde_json::to_string(&browser::tools()).unwrap());}'
$code |Set-Content -LiteralPath "$folder/catalog.rs" -Encoding utf8NoBOM
. "$PSScriptRoot/ReleaseLibrary.ps1"
$lib=Get-LiteReleaseLibrary $deps serde_json
& rustc --edition 2024 "$folder/catalog.rs" --extern "serde_json=$($lib.FullName)" -L "dependency=$deps" -o "$folder/catalog.exe"
if($LASTEXITCODE -ne 0){throw 'Cannot build catalog'}
& "$folder/catalog.exe"|Set-Content -LiteralPath "$folder/tools.json" -Encoding utf8NoBOM
if($LASTEXITCODE -ne 0){throw 'Cannot write catalog'}
