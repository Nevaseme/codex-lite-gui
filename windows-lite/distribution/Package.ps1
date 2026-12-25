# Windows PowerShell 7. The desktop app is Rust. Only setup and maintenance
# use Windows' built-in .NET Framework so no additional runtime is required.
[CmdletBinding()]
param(
    [string]$Bundle="$PSScriptRoot/../../target/Lite/build/default",
    [string]$Output="$PSScriptRoot/../../target/Lite/release",
    [string]$Tag
)
$ErrorActionPreference='Stop'
$source=(Get-Item -LiteralPath $Bundle).FullName
$version=(Get-Content -LiteralPath "$source/VERSION" -Raw).Trim()
if($version -cnotmatch '^(0|[1-9][0-9]{0,3})\.(0|[1-9][0-9]{0,3})\.(0|[1-9][0-9]{0,3})$'){throw 'Invalid version'}
if($Tag -and $Tag -cne "v$version"){throw 'Tag and version do not match'}
$expected=@('codex-lite-gui.exe','codex-session.exe','Agent.ps1','Mobile.ps1','Measure.ps1','LICENSE','LICENSE-APACHE','LICENSE-kiro-mcp-server','README.md','VERSION')
$hashes=@{}
foreach($line in Get-Content -LiteralPath "$source/SHA256SUMS"){
    if($line -cnotmatch '^([a-f0-9]{64})  ([A-Za-z0-9._-]+)$'){throw 'Invalid manifest'}
    if($hashes.ContainsKey($Matches[2])){throw 'Duplicate manifest entry'}
    $hashes[$Matches[2]]=$Matches[1]
}
if($hashes.Count -ne $expected.Count){throw 'Only the standard distribution build can be published'}
foreach($name in $expected){
    $item=Get-Item -LiteralPath "$source/$name"
    if($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or (Get-FileHash -LiteralPath $item.FullName).Hash -ne $hashes[$name]){throw "Unexpected file $name"}
}
$meta=& "$source/codex-lite-gui.exe" --qa-build-info | ConvertFrom-Json
if($LASTEXITCODE -or !$meta -or $meta.qa -ne $false -or $meta.version -cne $version){throw 'Binary version or QA mode does not match'}
$out=(New-Item -ItemType Directory -Path $Output -Force).FullName
$temp=(New-Item -ItemType Directory -Path (Join-Path $out ('.pack-'+[Guid]::NewGuid().ToString('N')))).FullName
$csc=Join-Path $env:WINDIR 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
function New-LiteIcon {
    # Generate the application glyph at several sizes. No downloaded artwork.
    Add-Type -AssemblyName System.Drawing
    $images=foreach($size in 16,32,48,64,128,256) {
        $image=[Drawing.Bitmap]::new($size,$size)
        $g=[Drawing.Graphics]::FromImage($image)
        $g.SmoothingMode=[Drawing.Drawing2D.SmoothingMode]::AntiAlias
        $g.ScaleTransform($size/64.0,$size/64.0)
        $shape=[Drawing.Drawing2D.GraphicsPath]::new()
        foreach($arc in @(@(1,1,180),@(37,1,270),@(37,37,0),@(1,37,90))){$shape.AddArc($arc[0],$arc[1],26,26,$arc[2],90)}
        $shape.CloseFigure()
        $fill=[Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(23,38,61))
        $g.FillPath($fill,$shape)
        $pen=[Drawing.Pen]::new([Drawing.Color]::White,5)
        $pen.StartCap=$pen.EndCap=[Drawing.Drawing2D.LineCap]::Round
        $g.DrawLine($pen,15,21,27,32);$g.DrawLine($pen,27,32,15,43)
        $pen.Color=[Drawing.Color]::FromArgb(91,225,196)
        $g.DrawLine($pen,33,43,48,43)
        $ms=[IO.MemoryStream]::new()
        $image.Save($ms,[Drawing.Imaging.ImageFormat]::Png)
        [pscustomobject]@{Size=$size%256;Data=$ms.ToArray()}
        foreach($x in $ms,$pen,$shape,$fill,$g,$image){$x.Dispose()}
    }
    $bw=[IO.BinaryWriter]::new([IO.File]::Create("$temp\lite.ico"))
    try{
        $bw.Write([uint16]0);$bw.Write([uint16]1);$bw.Write([uint16]$images.Count)
        $offset=6+16*$images.Count
        foreach($img in $images){
            $bw.Write([byte]$img.Size);$bw.Write([byte]$img.Size);$bw.Write([uint16]0)
            $bw.Write([uint16]1);$bw.Write([uint16]32)
            $bw.Write([int]$img.Data.Length);$bw.Write([int]$offset)
            $offset+=$img.Data.Length
        }
        foreach($img in $images){$bw.Write([byte[]]$img.Data)}
    }finally{$bw.Dispose()}
}
function Build-LiteExecutable([string]$Name,[string]$Kind,[string[]]$Extra){
    $sources=@("$PSScriptRoot\Boot.cs","$temp\Build.cs")
    if($Kind -ne 'LAUNCHER'){
        $sources+=@('Feed.cs','Integration.cs','Package.cs','Program.cs')|ForEach-Object { Join-Path $PSScriptRoot $_ }
    }
    & $csc /nologo /optimize+ /codepage:65001 /target:winexe /platform:x64 "/out:$temp\$Name" "/define:$Kind" "/win32icon:$temp\lite.ico" "/win32manifest:$PSScriptRoot\app.manifest" /r:System.IO.Compression.dll /r:System.Web.Extensions.dll @Extra @sources
    if($LASTEXITCODE){throw "Compilation failed for $Name"}
}
function Test-LiteExecutable([string]$Name){
    $p=Start-Process -FilePath "$temp\$Name" -ArgumentList '--verify' -WindowStyle Hidden -Wait -PassThru
    if($p.ExitCode -ne 0){throw "Invalid distribution $Name"}
}
try {
    New-LiteIcon
    $attributes='[assembly:System.Reflection.AssemblyProduct("Codex Lite")][assembly:System.Reflection.AssemblyVersion("'+$version+'.0")]'
    Set-Content -LiteralPath "$temp\Build.cs" -Value $attributes -Encoding utf8
    Build-LiteExecutable 'CodexLite.exe' 'LAUNCHER'
    Build-LiteExecutable 'LiteMaintenance.exe' 'MANAGER'
    $dir=(New-Item -ItemType Directory -Path "$temp/versions/$version").FullName
    foreach($name in $expected){Copy-Item -LiteralPath "$source/$name" -Destination $dir}
    Move-Item -LiteralPath "$temp/LiteMaintenance.exe" -Destination $dir
    $manifest=foreach($file in Get-ChildItem -LiteralPath $dir -File|Sort-Object Name){
        (Get-FileHash -LiteralPath $file.FullName).Hash.ToLowerInvariant()+"  "+$file.Name
    }
    Set-Content -LiteralPath "$dir/SHA256SUMS" -Value $manifest -Encoding ascii
    Set-Content -LiteralPath "$temp/active.txt" -Value $version -NoNewline -Encoding ascii
    Test-LiteExecutable 'CodexLite.exe'
    $zipName='CodexLite-windows-x64-portable.zip'
    $zip=[IO.Compression.ZipFile]::Open("$temp\$zipName",'Create')
    try {
        $entries=@('CodexLite.exe','active.txt')+@(Get-ChildItem -LiteralPath $dir -File|ForEach-Object {"versions/$version/"+$_.Name})
        foreach($entry in $entries){
            $null=[IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip,"$temp/$entry",$entry,[IO.Compression.CompressionLevel]::Optimal)
        }
    }finally{$zip.Dispose()}
    $hash=(Get-FileHash -LiteralPath "$temp\$zipName").Hash.ToLowerInvariant()
    $code=$attributes+'internal static class Build { internal const string Version="'+$version+'", Hash="'+$hash+'"; }'
    Set-Content -LiteralPath "$temp\Build.cs" -Value $code -Encoding utf8
    Build-LiteExecutable 'CodexLite-Setup.exe' 'SETUP' @("/resource:$temp\$zipName,Package.zip")
    Test-LiteExecutable 'CodexLite-Setup.exe'
    $sums=foreach($name in 'CodexLite-Setup.exe',$zipName){
        (Get-FileHash -LiteralPath "$temp/$name").Hash.ToLowerInvariant()+"  "+$name
    }
    Set-Content -LiteralPath "$temp/SHA256SUMS.txt" -Value $sums -Encoding ascii
    foreach($name in 'CodexLite-Setup.exe',$zipName,'SHA256SUMS.txt'){
        $dest=Join-Path $out $name
        if((Test-Path -LiteralPath $dest) -and ((Get-Item -LiteralPath $dest -Force).Attributes -band ([IO.FileAttributes]::Directory -bor [IO.FileAttributes]::ReparsePoint))){throw "Invalid target $dest"}
        [IO.File]::Move("$temp/$name",$dest,$true)
    }
    Write-Host "Prepared v$version at $out"
    $sums
} finally {
    $node=Get-Item -LiteralPath $temp -Force
    if($node.Parent.FullName -ne $out -or $node.Name -notmatch '^\.pack-[0-9a-f]{32}$' -or
       (Resolve-Path -LiteralPath $temp).Path -ne $temp -or ($node.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
       (Get-ChildItem -LiteralPath $temp -Recurse -Force -Attributes ReparsePoint)){throw 'Unexpected staging directory'}
    Remove-Item -LiteralPath $temp -Recurse -Force
}
