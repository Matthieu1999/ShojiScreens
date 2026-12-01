# Draws the ShojiScreens icon at every size Windows uses, and writes shojiscreens.ico and
# shojiscreens.png next to this script. A shoji panel: a walnut frame over paper, split into
# zones by a post and a rail, with the zone a window snaps into in blue.
# Run it again after changing the drawing: powershell -File assets\make-icon.ps1
Add-Type -AssemblyName System.Drawing

$wood = [Drawing.Color]::FromArgb(255, 74, 52, 38)
$paper = [Drawing.Color]::FromArgb(255, 246, 239, 226)
$accent = [Drawing.Color]::FromArgb(255, 47, 125, 225)

function New-RoundedPath([float]$x, [float]$y, [float]$w, [float]$h, [float]$r) {
  $p = New-Object Drawing.Drawing2D.GraphicsPath
  if ($r -lt 1) { $p.AddRectangle((New-Object Drawing.RectangleF($x, $y, $w, $h))); return $p }
  $d = 2 * $r
  $p.AddArc($x, $y, $d, $d, 180, 90)
  $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
  $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
  $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
  $p.CloseFigure()
  $p
}

# Whole pixels everywhere, so small sizes stay sharp.
function New-IconBitmap([int]$s) {
  $b = New-Object Drawing.Bitmap($s, $s, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [Drawing.Graphics]::FromImage($b)
  $g.SmoothingMode = 'AntiAlias'
  $margin = if ($s -ge 32) { [Math]::Round($s * 0.03) } else { 0 }
  $frame = [Math]::Max(1, [Math]::Round($s * 0.085))
  $bar = [Math]::Max(1, [Math]::Round($s * 0.06))
  $radius = [Math]::Round($s * 0.18)
  $outer = $s - 2 * $margin
  $g.FillPath((New-Object Drawing.SolidBrush $wood), (New-RoundedPath $margin $margin $outer $outer $radius))

  $x0 = $margin + $frame; $y0 = $margin + $frame; $inner = $outer - 2 * $frame
  $innerPath = New-RoundedPath $x0 $y0 $inner $inner ([Math]::Max(0, $radius - $frame))
  $g.SetClip($innerPath)
  $g.SmoothingMode = 'None'
  $g.FillRectangle((New-Object Drawing.SolidBrush $paper), $x0, $y0, $inner, $inner)
  $post = $x0 + [Math]::Round($inner * 0.42) - [Math]::Floor($bar / 2)
  $rail = $y0 + [Math]::Round($inner * 0.5) - [Math]::Floor($bar / 2)
  $g.FillRectangle((New-Object Drawing.SolidBrush $accent), $x0, $y0, $post - $x0, $inner)
  $woodBrush = New-Object Drawing.SolidBrush $wood
  $g.FillRectangle($woodBrush, $post, $y0, $bar, $inner)
  $g.FillRectangle($woodBrush, $post + $bar, $rail, $x0 + $inner - $post - $bar, $bar)
  $g.Dispose()
  $b
}

# A 32-bit bitmap entry, as icons store their small sizes: header, pixels bottom-up, empty mask.
function ConvertTo-IconDib($bmp) {
  $s = $bmp.Width
  $data = $bmp.LockBits((New-Object Drawing.Rectangle(0, 0, $s, $s)), 'ReadOnly', [Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $pixels = New-Object byte[] ($s * $s * 4)
  [Runtime.InteropServices.Marshal]::Copy($data.Scan0, $pixels, 0, $pixels.Length)
  $bmp.UnlockBits($data)
  $ms = New-Object IO.MemoryStream
  $w = New-Object IO.BinaryWriter($ms)
  $w.Write([UInt32]40); $w.Write([Int32]$s); $w.Write([Int32]($s * 2))
  $w.Write([UInt16]1); $w.Write([UInt16]32); $w.Write([UInt32]0); $w.Write([UInt32]0)
  $w.Write([Int32]0); $w.Write([Int32]0); $w.Write([UInt32]0); $w.Write([UInt32]0)
  for ($row = $s - 1; $row -ge 0; $row--) { $w.Write($pixels, $row * $s * 4, $s * 4) }
  $w.Write([byte[]]::new([Math]::Ceiling($s / 32) * 4 * $s))
  , $ms.ToArray()  # the comma keeps the bytes as one array
}

$sizes = 16, 20, 24, 32, 40, 48, 64, 256
$images = foreach ($s in $sizes) {
  $bmp = New-IconBitmap $s
  if ($s -eq 256) {
    $bmp.Save((Join-Path $PSScriptRoot 'shojiscreens.png'), [Drawing.Imaging.ImageFormat]::Png)
    $ms = New-Object IO.MemoryStream
    $bmp.Save($ms, [Drawing.Imaging.ImageFormat]::Png)
    , $ms.ToArray()
  } else {
    , (ConvertTo-IconDib $bmp)
  }
  $bmp.Dispose()
}

# ICO file: bitmaps for the small sizes, PNG for 256 px.
$out = New-Object IO.MemoryStream
$w = New-Object IO.BinaryWriter($out)
$w.Write([UInt16]0); $w.Write([UInt16]1); $w.Write([UInt16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
  $side = [byte]($sizes[$i] % 256)  # 0 means 256
  $w.Write($side); $w.Write($side); $w.Write([byte]0); $w.Write([byte]0)
  $w.Write([UInt16]1); $w.Write([UInt16]32)
  $w.Write([UInt32]$images[$i].Length); $w.Write([UInt32]$offset)
  $offset += $images[$i].Length
}
foreach ($image in $images) { $w.Write($image) }
[IO.File]::WriteAllBytes((Join-Path $PSScriptRoot 'shojiscreens.ico'), $out.ToArray())
"wrote shojiscreens.ico ($($sizes -join ', ') px) and shojiscreens.png"
