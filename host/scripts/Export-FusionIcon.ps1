# 仅在修改图标矢量稿后运行。发布直接使用仓库中的 ICO 和 PNG。
# 需要带 RSVG 的 ImageMagick 7。小图标使用单独的 16 单位画布。
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$resources = Join-Path $PSScriptRoot '../resources'
$frames = @()
$build = Join-Path $PSScriptRoot '../../.tmp/fusion-icon'
$null = New-Item -ItemType Directory -Path $build -Force
foreach ($size in 16, 20, 24, 28, 32, 40, 48, 64, 96, 128, 256) {
    $file = if ($size -le 28) { 'fusion-small.svg' } else { 'fusion.svg' }
    $svg = Join-Path $resources $file
    $png = Join-Path $build "$size.png"
    & magick -background none -size "$($size)x$size" "RSVG:$svg" -strip "PNG32:$png"
    if ($LASTEXITCODE -ne 0) { throw "无法渲染 $size 像素图标" }
    $frames += $png
}
$ico = Join-Path $build 'fusion.ico'
& magick @frames $ico
if ($LASTEXITCODE -ne 0) { throw '无法生成多尺寸图标' }
$dimensions = & magick identify -format "%wx%h " $ico
if ($LASTEXITCODE -ne 0 -or $dimensions.Trim() -ne '16x16 20x20 24x24 28x28 32x32 40x40 48x48 64x64 96x96 128x128 256x256') {
    throw 'ICO 尺寸不完整'
}
Copy-Item -LiteralPath $ico -Destination (Join-Path $resources 'fusion.ico')
Copy-Item -LiteralPath (Join-Path $build '28.png') -Destination (Join-Path $resources 'fusion-title.png')
