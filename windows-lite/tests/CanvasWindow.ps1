# Only touches the synthetic QA window whose PID/handle are held by this test.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Fixture,
      [Parameter(Mandatory)][ValidatePattern('^CanvasQA[0-9a-f]{12}$')][string]$Name,
      [ValidateSet('Open','Check','Close')][string]$Mode='Check')
$ErrorActionPreference='Stop'
$root=(Resolve-Path -LiteralPath $Fixture).Path
$exe=Join-Path $root 'LiteCanvas.exe'
if($Mode -eq 'Open'){
    if((Get-Process -Name LiteCanvas -ErrorAction SilentlyContinue) -or (Test-Path -LiteralPath "$root/$Name.csv")){throw 'Existing fixture'}
    if(!(Test-Path -LiteralPath $exe)){
        & "$env:WINDIR/Microsoft.NET/Framework64/v4.0.30319/csc.exe" /nologo /target:winexe /r:System.Windows.Forms.dll /r:System.Drawing.dll "/out:$exe" (Get-Item -LiteralPath (Join-Path $PSScriptRoot 'ModelCanvas.cs')).FullName
        if($LASTEXITCODE){throw 'Compilation failed'}
    }
    $owned=Start-Process -FilePath $exe -ArgumentList $Name -WorkingDirectory $root -WindowStyle Hidden -PassThru
    for($i=0;$i -lt 100;$i++){
        if($owned.HasExited){throw 'Fixture exited'}
        if(Test-Path -LiteralPath "$root/$Name.ready"){break}
        Start-Sleep -Milliseconds 100
    }
    Start-Sleep -Milliseconds 250
}
$ids=(Get-Content -LiteralPath "$root/$Name.ready" -Raw).Split(',')
$target=Get-Process -Id ([int]$ids[0])
if($target.Path -ne $exe -or $target.MainWindowTitle -cne $Name -or $target.MainWindowHandle.ToInt64() -ne [long]$ids[1] -or
    ($owned -and $target.Id -ne $owned.Id)){throw 'Fixture identity mismatch'}
if($Mode -eq 'Close'){
    $null=New-Item -ItemType File -Path "$root/$Name.stop"
    if(!$target.WaitForExit(5000)){throw 'Fixture did not stop'}
}
$rows=@(Import-Csv -LiteralPath "$root/$Name.csv")
if(!$rows.Count -or $rows[0].event -ne 'start'){throw 'Incorrect initial state'}
if($Mode -ne 'Close' -and $rows.Count -ne 1){throw 'Fixture already used'}
Write-Host 'Canvas' $target.Id $ids[1] $rows[-1].event $rows[-1].inside $rows[-1].down $rows[-1].up $rows[-1].moves $rows[-1].wrong
