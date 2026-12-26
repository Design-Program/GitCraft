# Rebuilds the GitCraft how-to guide.
#  1. Takes fresh pictures of the app (picture-only preview screens).
#  2. Prints GitCraft-How-To.html to GitCraft-How-To-Guide.pdf with Microsoft Edge.
# Run from anywhere:  powershell -ExecutionPolicy Bypass -File app\guide\make-pdf.ps1 [-SkipShots] [-Exe path\to\gitcraft.exe]
# Afterwards rebuild the app: the PDF is built into the program (Help button, F1) and installed by Setup.
param([switch]$SkipShots, [string]$Exe)
$ErrorActionPreference = 'Stop'
$guide = $PSScriptRoot
$app = Split-Path $guide -Parent
$exe = if ($Exe) { (Resolve-Path $Exe).Path } else { Join-Path $app 'target\release\gitcraft.exe' }

if (-not $SkipShots) {
    if (-not (Test-Path $exe)) { throw "Build the app first (cargo build --release in $app)." }
    New-Item -ItemType Directory -Force (Join-Path $guide 'images') | Out-Null
    # picture name -> preview screen
    $shots = [ordered]@{
        'main' = ''; 'empty' = 'empty'; 'add' = 'add'; 'clone' = 'clone'; 'unset' = 'unset'
        'folder' = 'scroll:400'; 'commit' = 'scroll:900'; 'branch' = 'branch'; 'merge' = 'merge'
        'problem' = 'problem'; 'onbranch' = 'onbranch'; 'merged' = 'merged'; 'setup-welcome' = 'setup-welcome'; 'setup-location' = 'setup-location'
        'setup-options' = 'setup-options'; 'setup-done' = 'setup-done'
    }
    foreach ($k in $shots.Keys) {
        $env:GITCRAFT_PREVIEW = $shots[$k]
        $out = Join-Path $guide "images\$k.png"
        $p = Start-Process $exe -ArgumentList '--screenshot', "`"$out`"" -PassThru
        if (-not $p.WaitForExit(60000)) { $p.Kill(); Write-Warning "Timed out taking $k" }
    }
    Remove-Item Env:GITCRAFT_PREVIEW
}

# Close-ups of the top of the window (project name, branch and status bar)
# for the best-practice section, so the branch name is readable on paper.
Add-Type -AssemblyName System.Drawing
foreach ($k in 'onbranch', 'merged') {
    $src = Join-Path $guide "images\$k.png"
    if (-not (Test-Path $src)) { continue }
    $img = [System.Drawing.Image]::FromFile($src)
    $rect = New-Object System.Drawing.Rectangle 260, 0, ($img.Width - 260), 170
    $bmp = New-Object System.Drawing.Bitmap $rect.Width, $rect.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.DrawImage($img, (New-Object System.Drawing.Rectangle 0, 0, $rect.Width, $rect.Height), $rect, [System.Drawing.GraphicsUnit]::Pixel)
    $g.Dispose(); $img.Dispose()
    $bmp.Save((Join-Path $guide "images\$k-top.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}

$edge = @(
    "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
    "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe",
    "$env:ProgramFiles\Google\Chrome\Application\chrome.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw 'Microsoft Edge (or Chrome) is needed to make the PDF.' }

$html = Join-Path $guide 'GitCraft-How-To.html'
$pdf = Join-Path $guide 'GitCraft-How-To-Guide.pdf'
$url = ([Uri]$html).AbsoluteUri
$profileDir = Join-Path $env:TEMP "gitcraft-pdf-$PID"
$p = Start-Process $edge -ArgumentList @('--headless', '--disable-gpu', '--no-pdf-header-footer',
    "--user-data-dir=`"$profileDir`"", "--print-to-pdf=`"$pdf`"", $url) -PassThru -WindowStyle Hidden
$p.WaitForExit(120000) | Out-Null
Remove-Item $profileDir -Recurse -Force -ErrorAction SilentlyContinue
if (-not (Test-Path $pdf)) { throw 'The PDF was not created.' }
Copy-Item $pdf (Join-Path $app 'dist\GitCraft-How-To-Guide.pdf') -Force
Get-Item $pdf | Select-Object Name, @{ n = 'KB'; e = { [math]::Round($_.Length / 1KB) } }
