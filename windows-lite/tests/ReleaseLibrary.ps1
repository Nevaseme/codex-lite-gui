# Release mode examples can enable test-support and produce another set of
# GPUI rlibs. Match Cargo's actual bin dependency fingerprints, never mix them.
function Get-LiteReleaseLibrary([string]$DepsPath, [string]$Library, [string]$Consumer="app-*/bin-codex-gpui.json") {
    $fingerprints=Join-Path (Split-Path -Parent $DepsPath) '.fingerprint'
    $built=Get-ChildItem -Path "$fingerprints/$Consumer" -File |
        Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1
    if(!$built){throw 'Build codex-gpui in release mode first.'}
    $manifest=Get-Content -LiteralPath $built.FullName -Raw |ConvertFrom-Json -AsHashtable
    $expected=$null
    foreach($item in $manifest.deps) {
        if($item[1] -ceq $Library) {
            $expected=[Convert]::ToHexString([BitConverter]::GetBytes([uint64]$item[3]))
            break
        }
    }
    if(!$expected){throw "Missing dependency $Library in $built"}
    foreach($candidate in Get-ChildItem -LiteralPath $DepsPath -Filter "lib$Library-*.rlib"){
        $suffix=$candidate.BaseName.Split('-')[-1]
        $path=Join-Path $fingerprints "$($Library.Replace('_','-'))-$suffix/lib-$Library"
        if(!(Test-Path -LiteralPath $path)){$path=Join-Path $fingerprints "$Library-$suffix/lib-$Library"}
        if((Test-Path -LiteralPath $path) -and (Get-Content -LiteralPath $path -Raw).Trim() -eq $expected){
            return $candidate
        }
    }
    throw "No matching $Library for this release. Rebuild codex-gpui and rerun the probe."
}
