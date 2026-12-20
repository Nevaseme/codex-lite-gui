# Fixed, one-shot STA worker. No eval, file opens, saves, or application launches.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$phase = 2
try {
    $reader = [IO.StreamReader]::new([Console]::OpenStandardInput(), [Text.Encoding]::UTF8)
    $r = $reader.ReadToEnd() | ConvertFrom-Json
    function Assert-Edit($condition) {
        if (!$condition) {
            [Console]::WriteLine($MyInvocation.ScriptLineNumber)
            throw 'Rejected'
        }
    }
    function Same-Text($a,$b) { return [string]::Equals([string]$a,[string]$b,[StringComparison]::Ordinal) }
    function Check-Document($doc,$handle) {
        Assert-Edit ($null -ne $doc)
        Assert-Edit ([long]$handle -ne 0 -and [long]$handle -eq [long]$r.hwnd)
        Assert-Edit ((Same-Text $doc.FullName $r.document) -and !$doc.ReadOnly)
    }
    $before = [string]$r.before
    $after = [string]$r.after
    Assert-Edit ($after.Length -ge 1 -and $after.Length -le 512 -and $before.Length -le 512)
    Assert-Edit ($after.Trim().Length -gt 0 -and $after -notmatch '[\p{Cc}\p{Cf}]' -and !(Same-Text $before $after))
    $com = [Runtime.InteropServices.Marshal]
    switch -CaseSensitive ($r.app) {
        'Excel' {
            Assert-Edit ($r.target -cmatch '^([^!]{1,31})!([A-Z]{1,3}[1-9][0-9]{0,6})$')
            $name=$Matches[1]; $address=$Matches[2]
            $app = $com::GetActiveObject('Excel.Application')
            $doc = $app.ActiveWorkbook
            Check-Document $doc $app.Hwnd
            $sheet=$doc.ActiveSheet
            Assert-Edit ((Same-Text $sheet.Name $name) -and !$sheet.ProtectContents -and $app.Ready)
            $cell=$sheet.Range($address)
            Assert-Edit (Same-Text $cell.Address($false,$false) $address)
            Assert-Edit ((Same-Text $cell.Parent.Name $name) -and (Same-Text $cell.Parent.Parent.FullName $r.document))
            Assert-Edit ($cell.CountLarge -eq 1 -and !$cell.MergeCells -and !$cell.HasFormula -and !$cell.HasArray)
            Assert-Edit (!$cell.EntireRow.Hidden -and !$cell.EntireColumn.Hidden -and $cell.Hyperlinks.Count -eq 0)
            $value=$cell.Value2
            $updated=$after
            if ($after -cmatch '^-?(0|[1-9][0-9]{0,11})(\.[0-9]{1,3})?$') {
                Assert-Edit ($null -eq $value -or $value -is [double])
                $updated=[double]::Parse($after,[Globalization.CultureInfo]::InvariantCulture)
            } else {
                Assert-Edit (($value -is [string] -or $null -eq $value) -and $after -notmatch '^\s*[=+@''\-]')
                # Excel auto-converts unformatted dates, numbers and URLs.
                Assert-Edit ($cell.NumberFormat -eq '@')
            }
            Check-Document $app.ActiveWorkbook $app.Hwnd
            Assert-Edit ((Same-Text $app.ActiveSheet.Name $name) -and (Same-Text $cell.Address($false,$false) $address))
            Assert-Edit (!$cell.HasFormula -and (Same-Text $cell.Value2 $before))
            $phase=3
            $cell.Value2=$updated
            Assert-Edit (!$cell.HasFormula -and (Same-Text $cell.Value2 $updated))
        }
        'Word' {
            Assert-Edit ($r.target -cmatch '^paragraph:([1-9][0-9]{0,5})$')
            $i=[int]$Matches[1]
            $app=$com::GetActiveObject('Word.Application')
            $doc=$app.ActiveDocument
            Check-Document $doc $app.ActiveWindow.Hwnd
            Assert-Edit ($doc.ProtectionType -eq -1 -and !$doc.TrackRevisions)
            $range=$doc.Paragraphs.Item($i).Range.Duplicate
            Assert-Edit ($range.Characters.Last.Text -ceq [string][char]13 -and !$range.Information(12))
            $range.End=$range.End-1
            Assert-Edit (!$range.Fields.Count -and !$range.InlineShapes.Count -and !$range.ContentControls.Count -and !$range.Revisions.Count -and !$range.Comments.Count -and !$range.Hyperlinks.Count)
            Assert-Edit (!$range.Bookmarks.Count -and !$range.Font.Hidden -and $range.Font.Name)
            foreach ($key in 'Size','Bold','Italic','Underline','Color','StrikeThrough','Superscript','Subscript') {
                Assert-Edit ($range.Font.$key -ne 9999999)
            }
            Check-Document $app.ActiveDocument $app.ActiveWindow.Hwnd
            $current=$doc.Paragraphs.Item($i).Range
            Assert-Edit ($current.Start -eq $range.Start -and $current.End -eq ($range.End+1))
            Assert-Edit (Same-Text $range.Text $before)
            $phase=3
            $range.Text=$after
            Assert-Edit (Same-Text $doc.Paragraphs.Item($i).Range.Text ($after+[char]13))
        }
        'PowerPoint' {
            Assert-Edit ($r.target -cmatch '^slide:([1-9][0-9]{0,4}):shape:([1-9][0-9]{0,8})$')
            $i=[int]$Matches[1]; $id=[int]$Matches[2]
            $app=$com::GetActiveObject('PowerPoint.Application')
            $doc=$app.ActivePresentation
            # PowerPoint does not expose HWND over IDispatch here. Only an
            # unambiguous process with a single open deck and window qualifies.
            function Get-DeckWindow {
                $processes=@(Get-Process -Name POWERPNT)
                Assert-Edit ($processes.Count -eq 1 -and $app.Presentations.Count -eq 1 -and $app.Windows.Count -eq 1)
                return $processes[0].MainWindowHandle.ToInt64()
            }
            Check-Document $doc (Get-DeckWindow)
            $slide=$doc.Slides.Item($i)
            Assert-Edit (!$slide.SlideShowTransition.Hidden)
            $shapes=@($slide.Shapes | Where-Object { $_.Id -eq $id })
            Assert-Edit ($shapes.Count -eq 1 -and $shapes[0].Visible -and $shapes[0].Type -eq 17)
            $range=$shapes[0].TextFrame.TextRange
            Assert-Edit ($range.Runs().Count -eq 1)
            Check-Document $app.ActivePresentation (Get-DeckWindow)
            Assert-Edit ($slide.SlideIndex -eq $i -and (Same-Text $range.Text $before))
            $phase=3
            $range.Text=$after
            Assert-Edit (Same-Text $shapes[0].TextFrame.TextRange.Text $after)
        }
        default { throw 'Bad app' }
    }
    exit 0
} catch {
    # Output only the source line. The GUI discards stdout, the fixture runner
    # uses this to localize a rejected edit without printing document values.
    [Console]::WriteLine($_.InvocationInfo.ScriptLineNumber)
    exit $phase
}
