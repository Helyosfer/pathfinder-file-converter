# Windows denetimi: yan ikililer, biçim, clippy, Rust testleri, arayüz testleri ve derlemesi.
#   powershell -ExecutionPolicy Bypass -File scripts\windows\check.ps1
# target\windows-yan gerekir (scripts/build-ffmpeg-windows.sh). Kullanıcının veri klasörüne dokunmaz.
# Gerçek ekran kartı testi için: $env:PF_TEST_GPU = '1'
param([string]$Sidecars = 'target\windows-yan')
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..\..')

function Invoke-Step([string]$name, [scriptblock]$run) {
    Write-Host "`n== $name"
    & $run
    if ($LASTEXITCODE -ne 0) { throw "$name basarisiz ($LASTEXITCODE)" }
}

Write-Host '== yan ikililer'
$dir = (Resolve-Path $Sidecars).Path
foreach ($line in Get-Content "$dir\SHA256SUMS.txt") {
    $want, $name = $line -split '\s+\*?', 2
    if ((Get-FileHash "$dir\$name" -Algorithm SHA256).Hash -ne $want) { throw "SHA-256 uyusmuyor: $name" }
}
$ff = "$dir\pf-ffmpeg.exe"
$protocols = (& $ff -hide_banner -protocols) | Where-Object { $_ -match '^\s+\S+$' } | ForEach-Object { $_.Trim() } | Sort-Object -Unique
if (($protocols -join ' ') -ne 'file pipe') { throw "beklenmeyen protokoller: $protocols" }
if (-not ((& $ff -hide_banner -L) -match 'GNU Lesser General Public')) { throw 'pf-ffmpeg LGPL degil' }
$encoders = (& $ff -hide_banner -encoders) -join "`n"
foreach ($e in 'h264_mf', 'h264_nvenc', 'h264_vulkan', 'libvpx-vp9', 'aac', 'libopus') {
    if ($encoders -notmatch "\s$e\s") { throw "kodlayici yok: $e" }
}
if ($encoders -match 'openh264|libx26[45]') { throw 'beklenmeyen kodlayici' }

$env:PF_FFMPEG = $ff
$env:PF_LAME = "$dir\libmp3lame.dll"
$data = Join-Path ([IO.Path]::GetTempPath()) "pf-check-$PID"
New-Item -ItemType Directory $data | Out-Null
$env:PF_DATA_DIR = $data
try {
    Invoke-Step 'cargo fmt --check' { cargo fmt --all -- --check }
    Invoke-Step 'cargo clippy (uyari = hata)' { cargo clippy --workspace --all-targets --locked -- -D warnings }
    Invoke-Step 'cargo test' { cargo test --workspace --locked }
    Invoke-Step 'npm test' { npm test }
    Invoke-Step 'npm run build' { npm run build }
} finally {
    Remove-Item -Recurse -Force $data
}
Write-Host "`nHepsi gecti."
