# With no arguments, list device names and Tailscale IPs only. Opt in with -Phone and -Folder.
[CmdletBinding()]
param([string]$Phone,[string]$Folder,[string]$WatchThread,[switch]$Off)
$ErrorActionPreference='Stop'
$program=Join-Path $PSScriptRoot 'codex-session.exe'
if(!(Test-Path -LiteralPath $program)){$program=Join-Path $PSScriptRoot 'target\release\codex-session.exe'}
if($Off){& $program mobile-off;return}
$network=tailscale status --json | ConvertFrom-Json
if($network.BackendState -ne 'Running'){throw 'Tailscale is not running.'}
$devices=@($network.Peer.psobject.Properties.Value | Where-Object {$_.UserID -eq $network.Self.UserID})
if(!$Phone){
    $devices | Select-Object HostName,OS,Online,TailscaleIPs
    return
}
$selected=@($devices | Where-Object {$Phone -in $_.TailscaleIPs})
if($selected.Count -ne 1){throw 'Select one Tailscale IP belonging to your account.'}
if(!$Folder -or !(Test-Path -LiteralPath $Folder -PathType Container)){throw 'Choose the folder for the phone session.'}
$path=(Resolve-Path -LiteralPath $Folder).Path
$dns=$network.Self.DNSName.TrimEnd('.')
$login=$network.User.([string]$network.Self.UserID).LoginName
if(!$login -or !$dns.EndsWith('.ts.net')){throw 'Tailscale user and DNS name required.'}
$status=tailscale serve status --json | ConvertFrom-Json
if($LASTEXITCODE -ne 0 -or $status.Web -or $status.TCP -or $status.AllowFunnel){throw 'Existing Serve configuration detected. No change was made.'}
if($PSBoundParameters.ContainsKey('WatchThread')){
    if($WatchThread -notmatch '^[a-f0-9]{8}(-[a-f0-9]{4}){3}-[a-f0-9]{12}$'){throw 'Choose a single thread id.'}
    $details=& $program watch $dns $login $Phone $path $WatchThread | ConvertFrom-Json
}else{
    $details=& $program mobile $dns $login $Phone $path | ConvertFrom-Json
}
if(!$details.port -or !$details.key){throw 'Open Codex Lite GUI first and check the device and folder.'}
try{
    Write-Host "https://$dns/"
    Write-Host "One-hour key (do not share): $($details.key)"
    Write-Host 'Keep this console open. Press Ctrl+C to stop Serve and revoke the key.'
    # Foreground only. No persistent route, no Funnel.
    tailscale serve --https=443 "http://127.0.0.1:$($details.port)"
}finally{
    & $program mobile-off | Out-Null
}
