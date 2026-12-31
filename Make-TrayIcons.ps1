Add-Type -AssemblyName System.Drawing

$src = Join-Path $PSScriptRoot 'gamemode.ico'
$base = [System.Drawing.Icon]::new($src)
$sizes = @(16, 32, 48, 256)

function ConvertTo-DibIconBytes {
    param([int[]]$Sizes, [bool]$Active)

    $images = @()
    foreach ($s in $Sizes) {
        $bmp = [System.Drawing.Bitmap]::new($s, $s, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        try {
            $icon = [System.Drawing.Icon]::new($base, $s, $s)
            try { $g.DrawIcon($icon, [System.Drawing.Rectangle]::new(0, 0, $s, $s)) } finally { $icon.Dispose() }
            if ($Active) {
                $border = [Math]::Max(2, [int]($s / 16))
                $green = [System.Drawing.Brushes]::LimeGreen
                $g.FillRectangle($green, 0, 0, $s, $border)
                $g.FillRectangle($green, 0, $s - $border, $s, $border)
                $g.FillRectangle($green, 0, 0, $border, $s)
                $g.FillRectangle($green, $s - $border, 0, $border, $s)
                $dot = [Math]::Max(4, [int]($s / 4))
                $g.FillEllipse($green, $s - $dot - 1, $s - $dot - 1, $dot, $dot)
            }
        } finally {
            $g.Dispose()
        }
        $rect = [System.Drawing.Rectangle]::new(0, 0, $s, $s)
        $data = $bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $xorSize = $s * $s * 4
        $maskStride = (($s + 31) / 32) * 4
        $maskSize = [int]$maskStride * $s
        $entry = [byte[]]::new(40 + $xorSize + $maskSize)
        [BitConverter]::GetBytes([uint32]40).CopyTo($entry, 0)
        [BitConverter]::GetBytes([int32]$s).CopyTo($entry, 4)
        [BitConverter]::GetBytes([int32]($s * 2)).CopyTo($entry, 8)
        [BitConverter]::GetBytes([uint16]1).CopyTo($entry, 12)
        [BitConverter]::GetBytes([uint16]32).CopyTo($entry, 14)
        [BitConverter]::GetBytes([uint32]$xorSize).CopyTo($entry, 20)
        $row = [byte[]]::new($s * 4)
        $scan0 = $data.Scan0
        $stride = $data.Stride
        for ($y = $s - 1; $y -ge 0; $y--) {
            $src = [IntPtr]::Add($scan0, $y * $stride)
            [Runtime.InteropServices.Marshal]::Copy($src, $row, 0, $s * 4)
            $dst = 40 + ($s - 1 - $y) * $s * 4
            [Array]::Copy($row, 0, $entry, $dst, $row.Length)
        }
        $bmp.UnlockBits($data)
        $images += ,$entry
        $bmp.Dispose()
    }

    $count = $images.Count
    $header = [byte[]]::new(6 + 16 * $count)
    $header[2] = 1 # ICO type
    [BitConverter]::GetBytes([uint16]$count).CopyTo($header, 4)
    $offset = 6 + 16 * $count
    for ($i = 0; $i -lt $count; $i++) {
        $s = if ($Sizes[$i] -eq 256) { 0 } else { $Sizes[$i] }
        $e = 6 + 16 * $i
        $header[$e] = [byte]$s
        $header[$e + 1] = [byte]$s
        $header[$e + 4] = 1
        $header[$e + 6] = 32
        [BitConverter]::GetBytes([uint32]$images[$i].Length).CopyTo($header, $e + 8)
        [BitConverter]::GetBytes([uint32]$offset).CopyTo($header, $e + 12)
        $offset += $images[$i].Length
    }
    $out = [System.IO.MemoryStream]::new()
    $out.Write($header, 0, $header.Length)
    foreach ($img in $images) { $out.Write($img, 0, $img.Length) }
    $res = [byte[]]$out.ToArray()
    $out.Dispose()
    return $res
}

[IO.File]::WriteAllBytes((Join-Path $PSScriptRoot 'gamemode_off.ico'), (ConvertTo-DibIconBytes -Sizes $sizes -Active $false))
[IO.File]::WriteAllBytes((Join-Path $PSScriptRoot 'gamemode_on.ico'), (ConvertTo-DibIconBytes -Sizes $sizes -Active $true))
$base.Dispose()
'Created classic DIB icons gamemode_off.ico and gamemode_on.ico'
