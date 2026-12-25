[CmdletBinding()]
param([int]$Jobs=2, [string]$WindowsBackground, [string]$KiroAot)
$ErrorActionPreference='Stop'
if($KiroAot){$KiroAot=(Get-Item -LiteralPath $KiroAot).FullName}
$root=Split-Path -Parent $PSScriptRoot
$tools=Join-Path (Split-Path -Parent $root) 'codex-tools'
if(Test-Path "$tools\cargo\bin\cargo.exe"){
    $env:RUSTUP_HOME=Join-Path $tools rustup
    $env:CARGO_HOME=Join-Path $tools cargo
    $env:PATH="$env:CARGO_HOME\bin;$env:PATH"
}
$cmake=Join-Path $env:ProgramFiles 'Microsoft Visual Studio\18\Community\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin'
if(!(Get-Command cmake.exe -ErrorAction SilentlyContinue) -and (Test-Path -LiteralPath "$cmake\cmake.exe")){
    $env:PATH+=";$cmake"
}
$env:CARGO_BUILD_JOBS=$Jobs.ToString()
$env:CARGO_INCREMENTAL='0'
$env:CARGO_PROFILE_DEV_DEBUG='0'
$env:CARGO_PROFILE_TEST_DEBUG='0'
$release=Join-Path $root 'target\Lite\build\default'
if($WindowsBackground){
    $engine=(Get-Item -LiteralPath $WindowsBackground).FullName
    $release=Join-Path $root 'target\Lite\build\background'
}
Push-Location $root
try{
    cargo build --locked --release -p app --target x86_64-pc-windows-msvc
    if($LASTEXITCODE -ne 0){throw 'GUI build failed'}
    Push-Location $PSScriptRoot
    try{
        $bundle=$env:CODEX_LITE_BUNDLE_KIRO
        $env:CODEX_LITE_BUNDLE_KIRO=$null
        if($KiroAot){
            $runtime=(Get-Item -LiteralPath $KiroAot -ErrorAction Stop).FullName
            $env:CODEX_LITE_BUNDLE_KIRO='1'
        }
        $previous=$env:CARGO_HOME
        if(Test-Path "$tools\lite-cargo"){$env:CARGO_HOME="$tools\lite-cargo"}
        cargo test --locked --release
        if($LASTEXITCODE -ne 0){throw 'Session tests failed'}
        cargo build --release --locked
        if($LASTEXITCODE -ne 0){throw 'Session build failed'}
        if($WindowsBackground){
            python -X utf8 -B "$PSScriptRoot\background\prepare.py" $engine
            if($LASTEXITCODE -ne 0){throw 'Windows Background build failed'}
        }
    }finally{$env:CODEX_LITE_BUNDLE_KIRO=$bundle;$env:CARGO_HOME=$previous;Pop-Location}
    New-Item -ItemType Directory -Force -Path $release | Out-Null
    Copy-Item -LiteralPath "$root\target\x86_64-pc-windows-msvc\release\codex-gpui.exe" -Destination "$release\codex-lite-gui.exe"
    Copy-Item -LiteralPath "$PSScriptRoot\target\release\codex-session.exe","$PSScriptRoot\Mobile.ps1","$PSScriptRoot\Agent.ps1","$PSScriptRoot\Measure.ps1","$root\LICENSE" -Destination $release
    # Standalone bundles do not include the repository's docs tree.
    $readme=Get-Content -LiteralPath "$root/README.md" -Raw
    $readme=$readme -replace '\]\((docs/guide\.ja\.md|docs/distribution\.ja\.md|CHANGELOG\.md)', '](https://github.com/Nevaseme/codex-lite-gui/blob/main/$1'
    Set-Content -LiteralPath "$release/README.md" -Value $readme -NoNewline -Encoding utf8
    if($WindowsBackground){
        Copy-Item -LiteralPath "$PSScriptRoot\background\target\release\windows-background-lite.exe" -Destination $release
    }
    Copy-Item -LiteralPath "$root\vendor\gpui_windows\LICENSE-APACHE" -Destination $release
    if($KiroAot){Copy-Item -LiteralPath $runtime -Destination "$release/kiro-mcp-server-0.1.1-aot.exe"}
    Copy-Item -LiteralPath "$PSScriptRoot/src/kiro/LICENSE" -Destination "$release/LICENSE-kiro-mcp-server"
    $version=(Select-String -LiteralPath "$root/Cargo.toml" -Pattern '^version = "([0-9]+\.[0-9]+\.[0-9]+)"$').Matches
    if($version.Count -ne 1){throw 'Missing or ambiguous workspace version'}
    Set-Content -LiteralPath "$release/VERSION" -Value $version[0].Groups[1].Value -Encoding ascii
    $allowed=@('VERSION','codex-lite-gui.exe','codex-session.exe','windows-background-lite.exe','kiro-mcp-server-0.1.1-aot.exe','LICENSE','LICENSE-APACHE','LICENSE-kiro-mcp-server','LICENSE-Bun.md','Mobile.ps1','Agent.ps1','Measure.ps1','README.md')
    $files=Get-ChildItem -LiteralPath $release -Force |Where-Object Name -ne 'SHA256SUMS'|Sort-Object Name
    $manifest=foreach($file in $files){
        if($file.Name -notin $allowed -or $file.LinkType -or $file.PSIsContainer){throw "Unmanaged build output: $($file.Name)"}
        $digest=(Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        "$digest  $($file.Name)"
    }
    Set-Content -LiteralPath "$release/SHA256SUMS" -Value $manifest -Encoding ascii
    Write-Host "Ready: $release\codex-lite-gui.exe"
    Write-Host "To update the local copy after verification use ./windows-lite/Publish.ps1 -Package '$release'"
}finally{Pop-Location}
