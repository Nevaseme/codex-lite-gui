# Run in PowerShell 7 -NoProfile -STA. Use only disposable local data.
[CmdletBinding()]
param([ValidateSet('Excel','Word','PowerPoint')][string]$Application = 'Excel',[switch]$CheckPreviews)
$ErrorActionPreference = 'Stop'
$exe = @{ Excel = 'EXCEL'; Word = 'WINWORD'; PowerPoint = 'POWERPNT' }[$Application]
if (Get-Process -Name $exe -ErrorAction SilentlyContinue) { throw 'Office is in use' }
$root = Join-Path $env:TEMP ('lite-office-' + [guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $root)
$scriptPath = Join-Path $PSScriptRoot '..\..\crates\app\src\office_edit.ps1'
$worker = [scriptblock]::Create([IO.File]::ReadAllText((Resolve-Path $scriptPath).Path))
$app = $null
$doc = $null
function Test-Request([string]$Before, [string]$After, [int]$Code) {
    $request = @{app=$Application; hwnd=$window; document=$path; target=$target; before=$Before; after=$After}
    $child = New-Object System.Diagnostics.Process
    $child.StartInfo.FileName = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
    $child.StartInfo.Arguments = '-NoProfile -NonInteractive -STA -EncodedCommand '+ [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($worker.ToString()))
    $child.StartInfo.CreateNoWindow = $true
    $child.StartInfo.UseShellExecute = $false
    $child.StartInfo.RedirectStandardInput = $true
    [void]$child.Start()
    $bytes = [Text.Encoding]::UTF8.GetBytes(($request | ConvertTo-Json -Compress))
    $child.StandardInput.BaseStream.Write($bytes,0,$bytes.Length)
    $child.StandardInput.Close()
    if (!$child.WaitForExit(15000)) { $child.Kill(); throw 'Worker stalled' }
    if ($child.ExitCode -ne $Code) { throw "Expected $Code, received $($child.ExitCode)" }
    $child.Dispose()
}
try {
    $app = New-Object -ComObject "$Application.Application"
    if ($Application -eq 'Excel') {
        $doc = $app.Workbooks.Add()
        $sheet = $doc.ActiveSheet
        $sheet.Name = 'Items'
        $sheet.Range('B2').Value2 = 2.0
        $sheet.Range('C2').Value2 = 10.0
        $sheet.Range('D2').Formula = '=B2*C2'
        [void]$doc.Names.Add('XFE1','=Items!$B$2')
        $chart = $sheet.ChartObjects().Add(250,20,320,200).Chart
        $chart.SetSourceData($sheet.Range('D2:D3'))
        $other = $doc.Sheets.Add()
        $other.Range('A1').Value2 = 'other'
        $sheet.Activate()
        $path = Join-Path $root 'fixture.xlsx'
        $doc.SaveAs($path,51)
        $sheet.Range('C2').Value2 = 23.0
        $window = $app.Hwnd
        $target = 'Items!XFE1'
        Test-Request '2' '3' 2
        $target = 'Items!B2'
        Test-Request '9' '3' 2
        Test-Request '2' '=1+1' 2
        Test-Request '2' '3' 0
        Test-Request '2' '4' 2
        function Test-Workbook {
            $values=@($doc.Sheets.Item('Items').ChartObjects().Item(1).Chart.SeriesCollection(1).Values)
            if($values[0] -ne 69) {throw 'Chart did not reflect formula result'}
            if ($doc.Sheets.Item('Items').Range('D2').Value2 -ne 69 -or
                $doc.Sheets.Item('Items').Range('C2').Value2 -ne 23 -or
                $doc.Sheets.Item('Items').ChartObjects().Count -ne 1 -or
                $doc.Sheets.Item($otherName).Range('A1').Value2 -ne 'other') {throw 'Wrong workbook contents'}
        }
        $otherName = $other.Name
        if ($doc.Saved) { throw 'Unexpected save' }
        Test-Workbook
        $doc.Save()
        $doc.Close($false)
        $doc = $app.Workbooks.Open($path)
        Test-Workbook
        if($CheckPreviews){$doc.ExportAsFixedFormat(0,(Join-Path $root 'fixture.pdf'))}
    } elseif ($Application -eq 'Word') {
        $doc = $app.Documents.Add()
        $doc.Content.Text = "keep`runchanged`rfinal"
        $path = Join-Path $root 'fixture.docx'
        $doc.SaveAs2($path,16)
        $doc.Range(0,4).Text = 'unsaved'
        $window = $app.ActiveWindow.Hwnd
        $target = 'paragraph:2'
        [void]$doc.Bookmarks.Add('Fixture', $doc.Range(8,12))
        Test-Request 'unchanged' '拒否' 2
        $doc.Bookmarks.Item('Fixture').Delete()
        Test-Request 'unchanged' '変更済み' 0
        Test-Request 'unchanged' 'retry' 2
        if ($doc.Saved -or $doc.Content.Text -ne "unsaved`r変更済み`rfinal`r") {throw 'Wrong text'}
        $doc.Save()
        $doc.Close(0)
        $doc = $app.Documents.Open($path)
        if ($doc.Content.Text -ne "unsaved`r変更済み`rfinal`r") {throw 'Wrong saved text'}
        if($CheckPreviews){$doc.ExportAsFixedFormat((Join-Path $root 'fixture.pdf'),17)}
    } else {
        # PowerPoint exposes no usable window handle for a windowless deck.
        $doc = $app.Presentations.Add(-1)
        $doc.Windows.Item(1).WindowState = 2
        $slide = $doc.Slides.Add(1,12)
        $shape = $slide.Shapes.AddTextbox(1,20,20,300,100)
        $shape.TextFrame.TextRange.Text = 'before'
        $path = Join-Path $root 'fixture.pptx'
        $doc.SaveAs($path,24)
        $doc.Slides.Add(2,12).Shapes.AddTextbox(1,20,20,300,100).TextFrame.TextRange.Text = 'other'
        $window = (Get-Process POWERPNT).MainWindowHandle.ToInt64()
        $target = "slide:1:shape:$($shape.Id)"
        Test-Request 'before' '編集後' 0
        Test-Request 'before' 'retry' 2
        if ($doc.Saved -or $shape.TextFrame.TextRange.Text -ne '編集後') {throw 'Wrong shape'}
        $doc.Save()
        $doc.Close()
        $doc = $app.Presentations.Open($path,0,0,0)
        if ($doc.Slides.Item(1).Shapes.Item(1).TextFrame.TextRange.Text -ne '編集後' -or
            $doc.Slides.Item(2).Shapes.Item(1).TextFrame.TextRange.Text -ne 'other') {throw 'Wrong saved shapes'}
        if($CheckPreviews){$doc.SaveCopyAs((Join-Path $root 'fixture.pdf'),32)}
    }
    if($CheckPreviews){
        $env:LITE_OFFICE_FIXTURE=$path
        & "$PSScriptRoot\..\..\target\preview-windows.exe" --ignored --exact saved_office_file --nocapture
        if ($LASTEXITCODE){throw 'Preview failed'}
    }
    Write-Output "$Application fixture verified"
} finally {
    if ($doc) {
        if ($Application -eq 'PowerPoint') { $doc.Saved=-1; $doc.Close() }
        elseif ($Application -eq 'Word') { $doc.Close(0) }
        else { $doc.Close($false) }
    }
    if ($app) {
        $collection = switch ($Application) { 'Excel' {'Workbooks'} 'Word' {'Documents'} 'PowerPoint' {'Presentations'} }
        if ($app.$collection.Count -eq 0) { $app.Quit() }
    }
}
