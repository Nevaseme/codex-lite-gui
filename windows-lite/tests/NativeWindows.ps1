# A local WinForms fixture. Operates only the controls in the new test window.
[CmdletBinding()]
param([string]$Fixture, [switch]$Passive)
$ErrorActionPreference = 'Stop'
if ($Fixture) {
    $name = $Fixture
    Add-Type -AssemblyName System.Windows.Forms
    if ($Passive) {
        # The unattended UIA test must not take keyboard focus from the user's app.
        Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing.Primitives,System.Drawing.Common,System.ComponentModel.Primitives,System.Windows.Forms.Primitives,System.ComponentModel,System.ComponentModel.TypeConverter -TypeDefinition @'
public sealed class PassiveTestWindow : System.Windows.Forms.Form {
    protected override bool ShowWithoutActivation => true;
    protected override System.Windows.Forms.CreateParams CreateParams {
        get {
            var p = base.CreateParams;
            p.ExStyle |= 0x08000000; // WS_EX_NOACTIVATE
            return p;
        }
    }
}
'@
        $form=New-Object PassiveTestWindow
    } else {
        $form=New-Object System.Windows.Forms.Form
    }
    $form.Text=$name;$form.Width=570;$form.Height=415
    $counter=New-Object System.Windows.Forms.Button
    $counter.Text='LiteCounter'; $counter.width=150; $counter.Left=15;$counter.Top=16
    $script:clickCount=0
    $counter.Add_Click({$script:clickCount++;$form.Text=$name+'_'+$script:clickCount})
    $form.Controls.Add($counter)
    foreach($pos in 65,115){
     $d=New-Object System.Windows.Forms.Button;$d.Text='Duplicate';$d.Left=20;$d.Top=$pos;$form.Controls.Add($d)
    }
    $check=New-Object System.Windows.Forms.CheckBox
    $check.Text='UseLite';$check.Left=210;$check.Top=15;$form.Controls.Add($check)
    $radio=New-Object System.Windows.Forms.RadioButton
    $radio.Text='Choice';$radio.Left=210;$radio.Top=65;$form.Controls.Add($radio)
    $label=New-Object System.Windows.Forms.Label
    $label.Text='Query';$label.Left=210;$label.Top=115;$form.Controls.Add($label)
    $inputBox=New-Object System.Windows.Forms.TextBox
    $inputBox.Text='NeverReadThis';$inputBox.Left=210;$inputBox.Top=145;$form.Controls.Add($inputBox)
    $inputBox.AccessibleName='Query'
    $inputBox.Add_TextChanged({if($inputBox.Text -eq 'LiteFill'){$label.Text='InputOK'}})
    $s=New-Object System.Windows.Forms.TextBox;$s.Text='FixtureSecret';$s.Top=160;$s.PasswordChar='*';$form.Controls.Add($s)
    $list=New-Object System.Windows.Forms.ListBox
    $list.AccessibleName='FixtureList';$list.Left=345;$list.Top=15;$list.Height=100
    foreach ($i in 1..30) { [void]$list.Items.Add("Row$i") }
    $form.Controls.Add($list)
    $folder=(Get-Location).Path
    $fileLabel=New-Object System.Windows.Forms.Label
    $fileLabel.Text='FileName';$fileLabel.Left=20;$fileLabel.Top=192;$form.Controls.Add($fileLabel)
    $fileBox=New-Object System.Windows.Forms.TextBox
    $fileBox.AccessibleName='FileName';$fileBox.Left=20;$fileBox.Top=215;$fileBox.Width=160
    $form.Controls.Add($fileBox)
    $result=New-Object System.Windows.Forms.Label
    $result.Text='NoFile';$result.Left=20;$result.Top=294;$result.Width=460
    $form.Controls.Add($result)
    $save=New-Object System.Windows.Forms.Button
    $save.Text='SaveAs';$save.Left=20;$save.Top=254;$form.Controls.Add($save)
    $save.Add_Click({
        if($fileBox.Text -cne '報告 01'){ $result.Text='WrongName';return }
        if($inputBox.Text -cne 'LiteFill'){ $result.Text='UnexpectedInput';return }
        $path=Join-Path $folder '報告 01.json'
        if(Test-Path -LiteralPath $path){$result.Text='Conflict';return}
        $data=@{query=$inputBox.Text;check=$check.Checked;choice=$radio.Checked}
        $file=[IO.File]::Open($path,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write)
        try{
            $bytes=[Text.Encoding]::UTF8.GetBytes(($data|ConvertTo-Json -Compress))
            $file.Write($bytes,0,$bytes.Length)
        }finally{$file.Dispose()}
        $result.Text='Saved'
    })
    $reset=New-Object System.Windows.Forms.Button
    $reset.Text='NewDocument';$reset.Width=120;$reset.Left=110;$reset.Top=254;$form.Controls.Add($reset)
    $reset.Add_Click({
        $inputBox.Clear();$check.Checked=$false;$radio.Checked=$false;$label.Text='Query'
        $result.Text='Empty'
    })
    $open=New-Object System.Windows.Forms.Button
    $open.Text='Reopen';$open.Left=246;$open.Top=254;$form.Controls.Add($open)
    $open.Add_Click({
        if($fileBox.Text -cne '報告 01'){ $result.Text='WrongName';return }
        $data=Get-Content -LiteralPath (Join-Path $folder '報告 01.json') -Raw |ConvertFrom-Json
        $inputBox.Text=$data.query;$check.Checked=$data.check;$radio.Checked=$data.choice
        $result.Text=if($inputBox.Text -ceq 'LiteFill' -and $check.Checked -and $radio.Checked){'Verified'}else{'WrongValues'}
    })
    # A delayed UI reaction must be observed without a second invocation.
    $delayed=New-Object System.Windows.Forms.Button
    $delayed.Text='Delayed';$delayed.Left=350;$delayed.Top=208;$delayed.Width=140
    $script:delayedClicks=0
    $response=New-Object System.Windows.Forms.Timer
    $response.Interval=180
    $response.Add_Tick({$response.Stop(); $delayed.Text="ResultReady$script:delayedClicks"})
    $delayed.Add_Click({$script:delayedClicks++;$response.Start()})
    $form.Controls.Add($delayed)
    $status=New-Object System.Windows.Forms.StatusStrip
    $status.AccessibleName='FixtureStatus';$form.Controls.Add($status)
    Add-Type -TypeDefinition 'using System;using System.Runtime.InteropServices;public class TesterVisible{[DllImport("user32.dll")]public static extern bool ShowWindowAsync(IntPtr h,int m);}'
    $form.Add_Shown({[void][TesterVisible]::ShowWindowAsync($form.Handle,4)})
    $timer=New-Object System.Windows.Forms.Timer
    $timer.Interval=300
    $timer.Add_Tick({$timer.Stop();[void][TesterVisible]::ShowWindowAsync($form.Handle,4)})
    $timer.Start()
    [System.Windows.Forms.Application]::Run($form)
    return
}
$workspace = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$temp = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ('lite-win-'+[guid]::NewGuid().ToString('N')))
$deps = Join-Path $workspace 'target\x86_64-pc-windows-msvc\release\deps'
$flags = @('--edition=2024','--target','x86_64-pc-windows-msvc','-L',"dependency=$deps",'-L',"dependency=$workspace\target\release\deps")
. "$PSScriptRoot/ReleaseLibrary.ps1"
foreach ($library in 'anyhow','windows') {
    $file = Get-LiteReleaseLibrary $deps $library
    if (!$file) { throw 'Build the Windows release first.' }
    $flags += @('--extern', "$library=$($file.FullName)")
}
& rustc @flags (Join-Path $PSScriptRoot 'native\windows_probe.rs') -o "$temp\probe.exe"
if ($LASTEXITCODE) {throw 'Cannot build Windows probe.'}
$name = 'LiteTestOnly'+[guid]::NewGuid().ToString('N')
$window = Start-Process -FilePath (Get-Command pwsh.exe).Source -ArgumentList @('-NoProfile','-STA','-File',('"' + $PSCommandPath + '"'),'-Fixture',$name,'-Passive') -WorkingDirectory $temp.FullName -WindowStyle Hidden -PassThru -RedirectStandardError "$temp\fixture.err"
try {
    Start-Sleep -Seconds 5
    if ($window.HasExited) {throw (Get-Content "$temp\fixture.err" -Raw)}
    & "$temp\probe.exe" $name
    if ($LASTEXITCODE) {throw 'Window automation regression.'}
    $saved=Get-Content -LiteralPath "$temp\報告 01.json" -Raw | ConvertFrom-Json
    if($saved.query -cne 'LiteFill' -or !$saved.check -or !$saved.choice){throw 'Saved values changed'}
    Write-Host 'PASS verified actual file in the isolated fixture folder'
} finally {
    if (!$window.HasExited) {
        [void]$window.CloseMainWindow()
        if (!$window.WaitForExit(3000)) {$window.Kill()}
    }
}
