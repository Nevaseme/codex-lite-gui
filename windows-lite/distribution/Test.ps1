[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Release,
    [Parameter(Mandatory)][string]$Tag
)
$ErrorActionPreference='Stop'
if($Tag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$'){throw 'Expected a stable version tag'}
$version=$Tag.Substring(1)
$releasePath=(Get-Item -LiteralPath $Release).FullName
$checksums=Get-Content -LiteralPath "$releasePath/SHA256SUMS.txt"
foreach($name in 'CodexLite-Setup.exe','CodexLite-windows-x64-portable.zip'){
    $hash=(Get-FileHash -LiteralPath "$releasePath/$name").Hash.ToLowerInvariant()
    if($checksums -cnotcontains "$hash  $name"){throw "Unexpected file hash for $name"}
}
if($checksums.Count -ne 2){throw 'Unrecognized release files'}
$setup=Start-Process -FilePath "$releasePath/CodexLite-Setup.exe" -ArgumentList '--verify' -WindowStyle Hidden -Wait -PassThru
if($setup.ExitCode){throw 'Setup embedded content check failed'}
$csc=Join-Path $env:WINDIR 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
$parent=(Get-Item -LiteralPath $env:TEMP).FullName
$sandbox=(New-Item -ItemType Directory -Path (Join-Path $parent ('lite-test-'+[Guid]::NewGuid().ToString('N')))).FullName
$previous=$env:LITE_QA_INSTALL
try {
    $env:LITE_QA_INSTALL=$sandbox
    $test=Join-Path $sandbox 'tests.exe'
    $sources=@('Boot.cs','Package.cs','Integration.cs','Feed.cs','Tests.cs')|ForEach-Object {Join-Path $PSScriptRoot $_}
    & $csc /nologo /codepage:65001 /target:exe /platform:x64 /define:TEST /r:System.IO.Compression.dll /r:System.Web.Extensions.dll "/out:$test" @sources
    if($LASTEXITCODE){throw 'Test compilation failed'}
    $zip=Join-Path $releasePath 'CodexLite-windows-x64-portable.zip'
    & $test $zip $version
    if($LASTEXITCODE){throw 'Installation test failed'}
    $portable=Join-Path $sandbox '日本語 portable'
    [IO.Compression.ZipFile]::ExtractToDirectory($zip,$portable)
    $check=Start-Process -FilePath "$portable/CodexLite.exe" -ArgumentList '--verify' -WindowStyle Hidden -Wait -PassThru
    if($check.ExitCode -ne 0 -or (Test-Path -LiteralPath "$portable/auto")){throw 'Portable verification failed'}
    $build=& "$portable/versions/$version/codex-lite-gui.exe" --qa-build-info |ConvertFrom-Json
    if($LASTEXITCODE -or !$build -or $build.version -ne $version -or $build.qa -ne $false){throw 'Wrong GUI'}
    Write-Host "PASS portable version and launch metadata $version"
}finally {
    $env:LITE_QA_INSTALL=$previous
    $dir=Get-Item -LiteralPath $sandbox -Force
    if($dir.Parent.FullName -ne $parent -or $dir.Name -notmatch '^lite-test-[0-9a-f]{32}$' -or
        (Resolve-Path -LiteralPath $sandbox).Path -ne $sandbox -or ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Get-ChildItem -LiteralPath $sandbox -Recurse -Force -Attributes ReparsePoint)){throw 'Unexpected test directory'}
    Remove-Item -LiteralPath $sandbox -Force -Recurse
}
