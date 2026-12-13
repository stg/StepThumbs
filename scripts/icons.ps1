<#
.SYNOPSIS
Generate editable icon artwork or build the Windows icon resources.
.EXAMPLE
.\scripts\icons.ps1 Originals
Regenerates the reference art and seeds any missing editable PNGs.
.EXAMPLE
.\scripts\icons.ps1 Build
Builds the resources from the editable PNGs under assets\icons.
#>
param(
    [Parameter(Mandatory, Position = 0)]
    [ValidateSet('Originals', 'Build')]
    [string] $Mode,
    [string] $OutputDirectory
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$art = Join-Path $repo 'assets/icons'
Add-Type -AssemblyName System.Drawing
if (-not ('StepThumbsIconArt' -as [type])) {
    Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;

public static class StepThumbsIconArt {
    public static void Original(string path, bool tray) {
        const int size = 1024;
        using (var image = new Bitmap(size, size, PixelFormat.Format32bppArgb))
        using (var graphics = Graphics.FromImage(image)) {
            graphics.Clear(tray ? Color.Transparent : Color.FromArgb(0, 120, 212));
            graphics.SmoothingMode = SmoothingMode.AntiAlias;
            graphics.PixelOffsetMode = PixelOffsetMode.Half;
            graphics.ScaleTransform(size / 16f, size / 16f);
            if (!tray) {
                graphics.TranslateTransform(1.5f, 1.5f);
                graphics.ScaleTransform(0.8125f, 0.8125f);
            }
            using (var frame = new Pen(Color.White, 1))
                graphics.DrawRectangle(frame, 0.5f, 2.5f, 15, 11);
            using (var pen = new Pen(Color.White, 2)) {
                pen.StartCap = LineCap.Flat;
                pen.EndCap = LineCap.Flat;
                pen.LineJoin = LineJoin.Round;
                using (var three = new GraphicsPath()) {
                    three.AddLine(2.8f, 5, 4.8f, 5);
                    three.AddBezier(4.8f, 5, 7, 5, 7, 8, 4.8f, 8);
                    three.AddBezier(4.8f, 8, 7, 8, 7, 11, 4.8f, 11);
                    three.AddLine(4.8f, 11, 2.8f, 11);
                    three.StartFigure();
                    three.AddLine(4.1f, 8, 5, 8);
                    graphics.DrawPath(pen, three);
                }
                using (var letter = new GraphicsPath()) {
                    letter.AddLine(9, 11, 9, 5);
                    letter.AddLine(9, 5, 10, 5);
                    letter.AddBezier(10, 5, 14, 5, 14, 11, 10, 11);
                    letter.CloseFigure();
                    graphics.DrawPath(pen, letter);
                }
            }
            image.Save(path, ImageFormat.Png);
        }
    }

    public static void Build(string sourcePath, string destination, int[] sizes,
                             int tint, string previewPath) {
        using (var source = new Bitmap(sourcePath)) {
            if (source.Width != source.Height)
                throw new ArgumentException("Icon artwork must be square: " + sourcePath);
            var frames = new byte[sizes.Length][];
            for (int i = 0; i < sizes.Length; i++) {
                int size = sizes[i];
                using (var frame = new Bitmap(size, size, PixelFormat.Format32bppArgb)) {
                    using (var graphics = Graphics.FromImage(frame))
                    using (var sampling = new ImageAttributes()) {
                        graphics.CompositingMode = CompositingMode.SourceCopy;
                        graphics.InterpolationMode = InterpolationMode.HighQualityBicubic;
                        graphics.PixelOffsetMode = PixelOffsetMode.Half;
                        sampling.SetWrapMode(WrapMode.TileFlipXY);
                        graphics.DrawImage(source, new Rectangle(0, 0, size, size),
                            0, 0, source.Width, source.Height, GraphicsUnit.Pixel, sampling);
                    }
                    if (tint >= 0) {
                        for (int y = 0; y < size; y++)
                            for (int x = 0; x < size; x++)
                                frame.SetPixel(x, y, Color.FromArgb(frame.GetPixel(x, y).A, tint, tint, tint));
                    }
                    if (size == 64 && !String.IsNullOrEmpty(previewPath))
                        frame.Save(previewPath, ImageFormat.Png);
                    using (var png = new MemoryStream()) {
                        frame.Save(png, ImageFormat.Png);
                        frames[i] = png.ToArray();
                    }
                }
            }
            using (var output = new BinaryWriter(File.Create(destination))) {
                output.Write((ushort)0);
                output.Write((ushort)1);
                output.Write((ushort)sizes.Length);
                int offset = 6 + 16 * sizes.Length;
                for (int i = 0; i < sizes.Length; i++) {
                    byte side = sizes[i] == 256 ? (byte)0 : (byte)sizes[i];
                    output.Write(side);
                    output.Write(side);
                    output.Write((ushort)0);
                    output.Write((ushort)1);
                    output.Write((ushort)32);
                    output.Write(frames[i].Length);
                    output.Write(offset);
                    offset += frames[i].Length;
                }
                foreach (var frame in frames)
                    output.Write(frame);
            }
        }
    }
}
'@
}

if ($Mode -eq 'Originals') {
    New-Item -ItemType Directory -Path $art -Force | Out-Null
    foreach ($name in 'app', 'tray') {
        $original = Join-Path $art "$name.original.png"
        $editable = Join-Path $art "$name.edit.png"
        [StepThumbsIconArt]::Original($original, ($name -eq 'tray'))
        if (-not (Test-Path -LiteralPath $editable)) {
            Copy-Item -LiteralPath $original -Destination $editable
        }
        Write-Output $editable
    }
    return
}

$appSource = Join-Path $art 'app.edit.png'
$traySource = Join-Path $art 'tray.edit.png'
foreach ($source in $appSource, $traySource) {
    if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
        throw "Missing $source. Run scripts\icons.ps1 Originals first."
    }
}

$compiler = (Get-Command rc.exe -ErrorAction SilentlyContinue).Source
if (-not $compiler) {
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
    $compiler = Get-ChildItem -LiteralPath $kits -Directory -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending |
        ForEach-Object { Join-Path $_.FullName 'x64/rc.exe' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
        Select-Object -First 1
}
if (-not $compiler) { throw 'Windows SDK resource compiler (rc.exe) was not found.' }

$appAssets = Join-Path $repo 'rust/app/assets'
$hostAssets = Join-Path $repo 'rust/host/assets'
$outputRoot = if ($OutputDirectory) { [IO.Path]::GetFullPath($OutputDirectory) } else { $repo }
$appOut = Join-Path $outputRoot 'rust/app/assets'
$hostOut = Join-Path $outputRoot 'rust/host/assets'
New-Item -ItemType Directory -Path $appOut, $hostOut -Force | Out-Null
if ($appOut -ne $appAssets) {
    Copy-Item -LiteralPath (Join-Path $appAssets 'app.rc'), (Join-Path $appAssets 'app.manifest') -Destination $appOut
    Copy-Item -LiteralPath (Join-Path $hostAssets 'app.rc') -Destination $hostOut
}
[StepThumbsIconArt]::Build($appSource, (Join-Path $appOut 'app.ico'),
    [int[]]@(16, 20, 24, 32, 40, 48, 64, 128, 256), -1, (Join-Path $appOut 'app.png'))
$traySizes = [int[]]@(16, 20, 24, 32, 40, 48, 64)
[StepThumbsIconArt]::Build($traySource, (Join-Path $appOut 'tray-dark.ico'), $traySizes, 255, $null)
[StepThumbsIconArt]::Build($traySource, (Join-Path $appOut 'tray-light.ico'), $traySizes, 0, $null)
foreach ($folder in $appOut, $hostOut) {
    Push-Location -LiteralPath $folder
    try {
        & $compiler /nologo /fo app.res app.rc
        if ($LASTEXITCODE -ne 0) { throw "Resource compilation failed in $folder" }
    } finally {
        Pop-Location
    }
}
Write-Output "Built ICO and RES files under $outputRoot"
