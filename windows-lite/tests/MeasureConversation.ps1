# PowerShell 7 x64, Windows 11. Observe an existing Lite instance for a bounded
# interval. Does not launch a model, read text, or send window messages.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][int] $GuiPid,
    [ValidateRange(1,300)][int] $Seconds=30
)
$ErrorActionPreference = 'Stop'
$gui = Get-Process -Id $GuiPid
if ($gui.ProcessName -notin 'codex-lite-gui','codex-gpui') { throw 'Expected a Lite window process ID' }
if (-not ('ConversationPeak' -as [type])) { Add-Type -Path "$PSScriptRoot/ConversationPeak.cs" }
$trace = [IO.Path]::GetTempFileName()
$stop = [Threading.CancellationTokenSource]::new()
try {
    $job = [ConversationPeak]::Sample($GuiPid,$trace,$stop.Token)
    try {
        $stop.CancelAfter([TimeSpan]::FromSeconds($Seconds))
        while (!$stop.IsCancellationRequested -and !$gui.HasExited -and !$job.IsCompleted) {
            Start-Sleep -Milliseconds 120
        }
    } finally {
        $stop.Cancel()
        $job.GetAwaiter().GetResult() | Out-Null
    }
    $peak = 0L
    $commit = 0L
    $count = 0
    $stamp = ''
    # Sum concurrent processes at each poll. The private and commit peaks
    # can occur at different times. Do not sum individual process maxima.
    Import-Csv -LiteralPath $trace | ForEach-Object {
        if ($_.us -ne $stamp) {
            $stamp = $_.us
            $count++
            $p = 0L
            $c = 0L
        }
        $p += [long]$_.privateKiB
        $c += [long]$_.commitKiB
        $peak = [Math]::Max($peak,$p)
        $commit = [Math]::Max($commit,$c)
    }
    if (!$count) { throw 'No process samples' }
    [pscustomobject]@{
        GuiPid=$GuiPid
        Samples=$count
        PeakPrivateMiB=[Math]::Round($peak/1024,2)
        PeakCommitMiB=[Math]::Round($commit/1024,2)
    }
} finally {
    $stop.Dispose()
    Remove-Item -LiteralPath $trace
}
