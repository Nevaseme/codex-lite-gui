# Run a separate Lite window with a local Agent Client Protocol server.
# Examples: .\Agent.ps1 -Check   or   .\Agent.ps1 -WorkingDirectory C:\work
# .\Agent.ps1 -Agent Custom -Executable C:\tools\agent.exe -AgentArgs @('acp')
[CmdletBinding()]
param(
    [ValidateSet('Antigravity','Custom')][string]$Agent='Antigravity',
    [string]$Executable,
    [string[]]$AgentArgs=@('acp'),
    [string]$WorkingDirectory=(Get-Location).Path,
    [switch]$Check,
    [switch]$PassThru,
    [switch]$Hidden
)
$ErrorActionPreference='Stop'
$gui=Get-Item -LiteralPath "$PSScriptRoot/codex-lite-gui.exe" -ErrorAction Stop
$cwd=Get-Item -LiteralPath $WorkingDirectory -ErrorAction Stop
if(!$cwd.PSIsContainer -or $cwd.PSProvider.Name -ne 'FileSystem'){throw '作業フォルダーを指定してください。'}
if(!$Executable){
    if($Agent -eq 'Custom'){throw 'Custom には -Executable が必要です。'}
    $Executable=Join-Path $env:LOCALAPPDATA 'agy/bin/agy.exe'
    if(!(Test-Path -LiteralPath $Executable -PathType Leaf)){
        $found=Get-Command agy.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if(!$found){throw 'agy.exe が見つかりません。Antigravity CLI を導入済みなら -Executable で場所を指定してください。'}
        $Executable=$found.Source
    }
}
$exe=Get-Item -LiteralPath $Executable
if($exe.PSIsContainer -or $exe.Extension -ne '.exe'){throw 'Windows の実行ファイルを指定してください。'}
if($Agent -eq 'Antigravity' -and ($AgentArgs.Count -ne 1 -or $AgentArgs[0] -cne 'acp')){
    throw 'Antigravity には agy acp を使用します。'
}
if($Check){
    if($Agent -eq 'Antigravity'){
        $probe=Start-Process -FilePath $exe.FullName -ArgumentList 'acp','--help' -WindowStyle Hidden -PassThru
        if(!$probe.WaitForExit(15000)){
            $probe.Kill()
            throw 'agy acp --help がタイムアウトしました。'
        }
        if($probe.ExitCode -ne 0){throw 'この agy.exe では acp が利用できません。'}
        Write-Host "Antigravity CLI の acp を確認しました。認証とモデルは未確認です。"
    } else {Write-Host "実行ファイルを確認しました。ACP 接続は未確認です。"}
    return
}
$start=[Diagnostics.ProcessStartInfo]::new()
$start.FileName=$gui.FullName
$start.WorkingDirectory=$cwd.FullName
$start.UseShellExecute=$false
if($Hidden){$start.WindowStyle=[Diagnostics.ProcessWindowStyle]::Hidden}
$start.EnvironmentVariables['CODEX_GPUI_ACP']=ConvertTo-Json -Compress -InputObject (@($exe.FullName)+$AgentArgs)
$start.EnvironmentVariables['CODEX_LITE_AGENT']=$Agent.ToLowerInvariant()
$start.EnvironmentVariables['CODEX_GPUI_CWD']=$cwd.FullName
$process=[Diagnostics.Process]::Start($start)
if($PassThru){$process}
