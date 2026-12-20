# A local WinForms fixture. Operates only the controls in the new test window.
[CmdletBinding()]
param([string]$Fixture)
$ErrorActionPreference = 'Stop'
if ($Fixture) {
    $name = $Fixture
    Add-Type -AssemblyName System.Windows.Forms
    $form=New-Object System.Windows.Forms.Form
    $form.Text=$name;$form.Width=520;$form.Height=350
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
    $inputBox.Add_TextChanged({if($inputBox.Text -eq 'LiteFill'){$label.Text='InputOK'}})
    $s=New-Object System.Windows.Forms.TextBox;$s.Text='FixtureSecret';$s.Top=160;$s.PasswordChar='*';$form.Controls.Add($s)
    $list=New-Object System.Windows.Forms.ListBox
    $list.AccessibleName='FixtureList';$list.Left=345;$list.Top=15;$list.Height=100
    foreach ($i in 1..30) { [void]$list.Items.Add("Row$i") }
    $form.Controls.Add($list)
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
foreach ($library in 'anyhow','windows') {
    $file = Get-ChildItem $deps -Filter "lib$library-*.rlib" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (!$file) { throw 'Build the Windows release first.' }
    $flags += @('--extern', "$library=$($file.FullName)")
}
& rustc @flags (Join-Path $PSScriptRoot 'native\windows_probe.rs') -o "$temp\probe.exe"
if ($LASTEXITCODE) {throw 'Cannot build Windows probe.'}
$name = 'LiteTestOnly'+[guid]::NewGuid().ToString('N')
$window = Start-Process -FilePath (Get-Command pwsh.exe).Source -ArgumentList @('-NoProfile','-STA','-File',('"' + $PSCommandPath + '"'),'-Fixture',$name) -WindowStyle Hidden -PassThru -RedirectStandardError "$temp\fixture.err"
try {
    Start-Sleep -Seconds 5
    if ($window.HasExited) {throw (Get-Content "$temp\fixture.err" -Raw)}
    & "$temp\probe.exe" $name
    if ($LASTEXITCODE) {throw 'Window automation regression.'}
} finally {
    if (!$window.HasExited) {
        [void]$window.CloseMainWindow()
        if (!$window.WaitForExit(3000)) {$window.Kill()}
    }
}
