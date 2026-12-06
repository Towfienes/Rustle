# Renders the logo SVGs to the files Rustle embeds. Needs Chrome (headless, transparent background).
#   png\awake-<size>.png      packed into Rustle.ico by build.rs
#   rgba\<state>-<size>.rgba  raw RGBA, straight alpha, for the tray, window, sidebar and farewell
# Edit gen.py, run `python gen.py`, then this script, then commit the SVGs, png\ and rgba\.
# Up to 24 px the flat mark is used: the 3D one turns to mush that small.
param([string]$Dir = $PSScriptRoot)
Add-Type -AssemblyName System.Drawing
$chrome = 'C:\Program Files\Google\Chrome\Application\chrome.exe'
$tmp = Join-Path $Dir '_render'
New-Item -ItemType Directory -Force $tmp, (Join-Path $Dir 'png'), (Join-Path $Dir 'rgba') | Out-Null

function Get-Master([string]$svg) {
    $html = Join-Path $tmp "$svg.html"
    $png = Join-Path $tmp "$svg.png"
    $src = ([Uri](Join-Path $Dir "$svg.svg")).AbsoluteUri
    Set-Content $html "<html><body style='margin:0;background:transparent'><img src='$src' width='512' height='512' style='display:block'></body></html>" -Encoding utf8NoBOM
    & $chrome --headless=new --disable-gpu --hide-scrollbars --allow-file-access-from-files `
        --default-background-color=00000000 --window-size=512,512 "--screenshot=$png" ([Uri]$html).AbsoluteUri 2>$null | Out-Null
    $deadline = (Get-Date).AddSeconds(20)
    while (-not (Test-Path $png) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
    [System.Drawing.Bitmap]::FromFile($png)
}

function Get-Scaled([System.Drawing.Bitmap]$master, [int]$size) {
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = 'HighQualityBicubic'; $g.PixelOffsetMode = 'HighQuality'; $g.CompositingMode = 'SourceCopy'
    $attr = New-Object System.Drawing.Imaging.ImageAttributes
    $attr.SetWrapMode([System.Drawing.Drawing2D.WrapMode]::TileFlipXY)
    $g.DrawImage($master, (New-Object System.Drawing.Rectangle 0, 0, $size, $size), 0, 0, $master.Width, $master.Height, 'Pixel', $attr)
    $g.Dispose(); $bmp
}

function Save-Rgba([System.Drawing.Bitmap]$bmp, [string]$path) {
    $n = $bmp.Width
    $out = New-Object byte[] ($n * $n * 4)
    for ($y = 0; $y -lt $n; $y++) {
        for ($x = 0; $x -lt $n; $x++) {
            $c = $bmp.GetPixel($x, $y); $i = ($y * $n + $x) * 4
            $out[$i] = $c.R; $out[$i + 1] = $c.G; $out[$i + 2] = $c.B; $out[$i + 3] = $c.A
        }
    }
    [IO.File]::WriteAllBytes($path, $out)
}

$masters = @{}
foreach ($st in 'awake', 'resting', 'game') {
    $masters["$st"] = Get-Master "rustle-$st"
    $masters["$st-flat"] = Get-Master "rustle-$st-flat"
}
function Get-Pick([string]$st, [int]$size) { if ($size -le 24) { $masters["$st-flat"] } else { $masters[$st] } }

foreach ($size in 16, 20, 24, 32, 40, 48, 64, 256) {
    $b = Get-Scaled (Get-Pick 'awake' $size) $size
    $b.Save((Join-Path $Dir "png\awake-$size.png"), [System.Drawing.Imaging.ImageFormat]::Png); $b.Dispose()
}
foreach ($st in 'awake', 'resting', 'game') {
    foreach ($size in 16, 20, 24, 32) {
        $b = Get-Scaled (Get-Pick $st $size) $size; Save-Rgba $b (Join-Path $Dir "rgba\$st-$size.rgba"); $b.Dispose()
    }
}
foreach ($size in 64, 96) {
    $b = Get-Scaled $masters['awake'] $size; Save-Rgba $b (Join-Path $Dir "rgba\awake-$size.rgba"); $b.Dispose()
}
# the farewell window fades the copper coin into the patina one
$b = Get-Scaled $masters['resting'] 96; Save-Rgba $b (Join-Path $Dir "rgba\resting-96.rgba"); $b.Dispose()
$masters.Values | ForEach-Object { $_.Dispose() }
Remove-Item -Recurse -Force $tmp
Get-ChildItem (Join-Path $Dir 'png'), (Join-Path $Dir 'rgba') | Select-Object Name, Length
