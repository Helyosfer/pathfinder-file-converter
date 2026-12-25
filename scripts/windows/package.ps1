# Windows paketleri: kurulum programı (NSIS, yönetici izni istemez) ve kurulumsuz ZIP.
#   powershell -ExecutionPolicy Bypass -File scripts\windows\package.ps1
# Önce scripts/build-ffmpeg-windows.sh (Linux + Docker) çıktısı target\windows-yan altında olmalı.
# Paketler imzasızdır. Çıktı: target\windows-paket\cikti
param([string]$Sidecars = 'target\windows-yan')
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..\..')
$root = (Get-Location).Path

function Invoke-Step([string]$name, [scriptblock]$run) {
    Write-Host "== $name"
    & $run
    if ($LASTEXITCODE -ne 0) { throw "$name basarisiz ($LASTEXITCODE)" }
}

foreach ($line in Get-Content (Join-Path $Sidecars 'SHA256SUMS.txt')) {
    $want, $name = $line -split '\s+\*?', 2
    $got = (Get-FileHash (Join-Path $Sidecars $name) -Algorithm SHA256).Hash
    if ($got -ne $want) { throw "SHA-256 uyusmuyor: $name" }
}

$work = Join-Path $root 'target\windows-paket'
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
$side = Join-Path $work 'yan'
$out = Join-Path $work 'cikti'
New-Item -ItemType Directory -Force "$side\licenses\ffmpeg", $out | Out-Null
Copy-Item "$Sidecars\pf-ffmpeg.exe", "$Sidecars\libmp3lame.dll" $side
Copy-Item "$Sidecars\licenses\*", "$Sidecars\buildconf.txt" "$side\licenses\ffmpeg"
Copy-Item LICENSE-MIT, LICENSE-APACHE $side
$version = (Get-Content src-tauri\tauri.conf.json -Raw | ConvertFrom-Json).version
$offer = (Get-Content scripts\windows\SOURCE-OFFER.txt -Raw).Replace('{VERSION}', $version)
[IO.File]::WriteAllText("$side\SOURCE-OFFER.txt", $offer)

$env:PYTHONUTF8 = '1'
$env:PF_LICENSE_TARGET = 'x86_64-pc-windows-msvc'
$notices = Join-Path $work 'bildirim'
Invoke-Step 'lisans metinleri' { python scripts\gen-licenses.py --collect-notices $notices }
Copy-Item -Recurse "$notices\app" "$side\licenses\app"
Copy-Item "$notices\inventory.json" "$side\licenses"

# C ve C++ calisma zamani ikiliye gomulur: temiz bir Windows'ta ek kurulum gerekmez.
# Derleyen kisinin klasorleri ikiliye yazilmaz.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$env:CARGO_ENCODED_RUSTFLAGS = @(
    '-Ctarget-feature=+crt-static'
    "--remap-path-prefix=$env:USERPROFILE=\build"
    "--remap-path-prefix=$cargoHome=\cargo"
    "--remap-path-prefix=$root=\src"
) -join [char]0x1f
# cmake paketi MSVC'de Release bayraklarini ezer ve Opus /O2'siz derlenir (cozme iki kat yavas).
# Yolun sonundaki cift ters bolu gerekli: teki kapanis tirnagini kacirir.
$env:CL = "/O2 /Ob2 /d1trimfile:`"$cargoHome\\`" /d1trimfile:`"$root\\`""
$env:CARGO_TARGET_DIR = Join-Path $root 'target\windows-yayin'
# Cargo, CL degisince C kitapligini yeniden derlemez; eski Opus kalmasin.
cargo clean --release -p opusic-sys
Invoke-Step 'uygulama ve kurulum programi' {
    npx tauri build --config src-tauri/tauri.windows-package.conf.json
}

Remove-Item Env:CL, Env:CARGO_ENCODED_RUSTFLAGS

$release = Join-Path $env:CARGO_TARGET_DIR 'release'
# Onceki surumlerin kurulum programi da burada kalir: yalniz bu surumunki alinir.
$setup = @(Get-ChildItem "$release\bundle\nsis\*_${version}_*-setup.exe")
if ($setup.Count -ne 1) { throw "kurulum programi sayisi: $($setup.Count)" }
Copy-Item $setup[0].FullName "$out\Pathfinder-$version-windows-x64-setup.exe"

$portable = Join-Path $work "Pathfinder-$version-windows-x64"
New-Item -ItemType Directory $portable | Out-Null
Copy-Item "$release\pathfinder.exe" "$portable\Pathfinder.exe"
Copy-Item -Recurse "$side\*" $portable
Compress-Archive -Path $portable -DestinationPath "$out\Pathfinder-$version-windows-x64-portable.zip"
Invoke-Step 'paket denetimi' {
    python scripts\windows\verify-package.py --sidecars $Sidecars --self-test (Get-Item "$out\*-portable.zip").FullName
}
Get-ChildItem $out -File | ForEach-Object {
    '{0}  {1}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
} | Set-Content -Encoding ascii "$work\SHA256SUMS.txt"
Move-Item "$work\SHA256SUMS.txt" $out
Get-ChildItem $out | Format-Table Name, Length
