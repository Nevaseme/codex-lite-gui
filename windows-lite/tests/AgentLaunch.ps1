# Disposable ACP peer, no installed agent or model call required.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Build,[Parameter(Mandatory)][string]$Fixture)
$ErrorActionPreference='Stop'
$dir=(Get-Item -LiteralPath $Build).FullName
$launcher=Join-Path $dir 'Agent.ps1'
$work=New-Item -ItemType Directory -Path (Join-Path $env:TEMP ("lite-acp-"+[guid]::NewGuid().ToString('N').Substring(0,7)))
$env:APPDATA="$work/app"
$env:LOCALAPPDATA="$work/local"
$env:CODEX_HOME="$work/home"
$env:USERPROFILE=$work.FullName
$env:LITE_ACP_LOG="$work/events"
[void](New-Item -ItemType Directory -Path $env:APPDATA,$env:LOCALAPPDATA,$env:CODEX_HOME,"$work/Agent Test")
$exe="$work/Agent Test/agy.exe"
Copy-Item -LiteralPath $Fixture -Destination $exe
. "$PSScriptRoot/WindowSmoke.ps1"
& $launcher -Executable $exe -Check
if((Get-Content $env:LITE_ACP_LOG -Raw).Trim() -ne 'help'){throw 'Unexpected check invocation'}
$ui=$null
try {
    $ui=& $launcher -Executable $exe -WorkingDirectory $work.FullName -PassThru -Hidden
    for($i=0;$i -lt 80;$i++) {
        if ($ui.HasExited){throw 'Agent UI exited before initialization'}
        $hwnd=[WindowSmoke]::Find($ui.Id)
        if($hwnd -and (Get-Content $env:LITE_ACP_LOG -Raw) -match 'initialized'){break}
        Start-Sleep -Milliseconds 250
    }
    if(!$hwnd -or (Get-Content $env:LITE_ACP_LOG -Raw) -notmatch 'initialized'){throw 'No ACP handshake'}
    if(![WindowSmoke]::ShowBehind($hwnd)){throw 'Cannot show the isolated test window'}
    Start-Sleep -Seconds 2
    function Send-WindowMessage($kind,$code,$arg) {
        if($ui.HasExited -or [WindowSmoke]::Find($ui.Id) -ne $hwnd -or ![WindowSmoke]::PostMessage($hwnd,$kind,$code,$arg)){
            throw 'Agent test window changed'
        }
    }
    foreach($ch in 'Reply with LITE_ACP_OK only. No tools.'.ToCharArray()){Send-WindowMessage 0x102 ([int]$ch) 1}
    Start-Sleep -Milliseconds 500
    Send-WindowMessage 0x100 13 0x1c0001
    Send-WindowMessage 0x101 13 -1071906815
    for($i=0;$i -lt 48;$i++) {
        if((Get-Content $env:LITE_ACP_LOG -Raw) -match 'answered'){break}
        if($ui.HasExited){throw 'Unexpected exit'}
        Start-Sleep -Milliseconds 250
    }
    if((Get-Content $env:LITE_ACP_LOG -Raw) -notmatch 'answered'){
        throw "No response. Test markers $(Get-Content $env:LITE_ACP_LOG)"
    }
    Start-Sleep -Seconds 1
    if(Test-Path -LiteralPath "$env:APPDATA/codex-gpui/state.json"){throw 'Main profile was modified'}
    if(Get-ChildItem -Path "$env:LOCALAPPDATA/CodexLite/*.sock" -ErrorAction SilentlyContinue){throw 'Codex session created'}
    if(![WindowSmoke]::PostMessage($hwnd,0x10,0,0) -or !$ui.WaitForExit(12000)){throw 'Agent UI did not close'}
    if(!(Get-ChildItem -Path "$env:APPDATA/lite-acp-*/state.json")){throw 'Missing separate agent profile'}
    $state=Get-Content -Path "$env:APPDATA/lite-acp-*/state.json" -Raw|ConvertFrom-Json
    if($state.prompt_history -notcontains 'Reply with LITE_ACP_OK only. No tools.'){throw 'Missing sent prompt'}
    Write-Host 'PASS isolated ACP window, path with spaces, handshake, workspace, prompt and close'
} finally {
    if($ui -and !$ui.HasExited -and $ui.Path -eq "$dir\codex-lite-gui.exe"){$ui.Kill($true);$ui.WaitForExit()}
}
