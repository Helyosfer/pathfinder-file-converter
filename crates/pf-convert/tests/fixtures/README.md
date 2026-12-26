# Test dosyaları

Hepsi bu proje için üretildi: kaynakları düz renkli yapay resimler. Dışarıdan alınmış fotoğraf ya da lisanslı içerik yok.
HEIC kodlayıcısı libheif 1.23.7 `heif-enc` (x265 4.4), AVIF kodlayıcısı libavif 1.4.2 `avifenc` (aom 3.15.3). Bu araçlar yalnızca dosyaları üretmek için kullanıldı; testler onlara ihtiyaç duymaz.

## HEIC

`exif.heic` sentetik 64×64 tek renkli bir görüntüden Pillow ve heif-enc ile üretildi. EXIF alanındaki işaret yapay test verisidir.

`exif.heic` dışında her resmin sol yarısı (220, 30, 30), sağ yarısı (30, 60, 200).

zune-heic 0.5.1 (ve 2026-12-19 tarihli `dev` dalı) 32 piksellik karolarda bir karo sütununu yanlış çözüyor. 64 piksel ve üstünde (kameraların kullandığı 512 dahil) sonuç libheif ile birebir aynı. Bu yüzden `grid.heic` 64 piksellik karolarla üretildi.

| Dosya | Boyut | Komut |
|---|---|---|
| `basic.heic` | 66×50 | `heif-enc -q 90` (8 bit, 4:2:0, kenarlar 8'in katı değil) |
| `grid.heic` | 200×140 | `heif-enc -q 90 --cut-tiles 64`: 4×3 karo, son karolar yarım (iPhone fotoğrafları gibi) |
| `alpha.heic` | 64×48 | `heif-enc -q 90`; sağ yarı tamamen saydam |
| `p3.heic` | 32×32 | Düz (200, 100, 50); `--colour_primaries 12 --transfer_characteristic 13 --matrix_coefficients 6` (Display P3, nclx) |
| `tenbit.heic` | 66×50 | `heif-enc -q 90 -b 10`, 16 bit PNG'den (10 bit) |

## AVIF

Döndürme ve aynalama ayırt edilebilsin diye desen: sol üst çeyrek kırmızı (220, 30, 30), sağ üst mavi (30, 60, 200), alt yarı yeşil (40, 170, 60). Hepsi `avifenc -q 90 -s 6`.

| Dosya | Boyut | Ek seçenekler |
|---|---|---|
| `basic.avif` | 66×50 | `-y 420` |
| `tenbit.avif` | 66×50 | `-y 420 -d 10` |
| `hdr.avif` | 66×50 | `-y 420 -d 10 --cicp 9/16/9` (BT.2020 + PQ; ton eşlenir) |
| `rotated.avif` | 64×48 → 48×64 | `-y 444 --irot 1` (saat yönünün tersine 90°) |
| `mirrored.avif` | 64×48 | `-y 444 --imir 0` (üst ↔ alt) |
| `cropped.avif` | 64×48 → 32×24 | `-y 444 --crop 32,0,32,24` (sağ üst çeyrek) |
| `grid.avif` | 192×128 | `-y 420 --grid 3x2` (64×64'lük 6 karo) |
| `alpha.avif` | 64×48 | `-y 444 --qalpha 100`; sol yarı kırmızı, sağ yarı tamamen saydam |
| `p3.avif` | 32×32 | Düz (200, 100, 50); `-q 95 -y 444 --cicp 12/13/6` (Display P3, nclx) |
| `icc.avif` | 32×32 | Düz (200, 100, 50); `-q 95 -y 444 --icc p3.icc` (moxcms'in Display P3 profili gömülü) |

## JPEG XL

Kodlayıcı libjxl 0.13.0 `cjxl`. Desen AVIF'teki gibi: sol üst çeyrek kırmızı (220, 30, 30), sağ üst mavi (30, 60, 200), alt yarı yeşil (40, 170, 60).

| Dosya | Boyut | Kaynak ve komut |
|---|---|---|
| `basic.jxl` | 66×50 | desen PNG, `-d 1` (düz kod akışı) |
| `alpha.jxl` | 64×48 | desen, sağ yarı tamamen saydam; `-d 1` |
| `gray.jxl` | 64×48 | gri: sol yarı 60, sağ yarı 200; `-d 1` |
| `sixteen.jxl` | 256×32 | 16 bit PPM geçiş (kırmızı 0→65535, yeşil tersi, mavi kırmızının yarısı); `-d 0` |
| `p3.jxl` | 32×32 | düz (200, 100, 50); `-d 0.5 -x color_space=RGB_D65_DCI_Rel_SRG` (Display P3, sayılarla) |
| `icc.jxl` | 32×32 | düz (200, 100, 50), PNG'ye `djxl --icc_out` ile alınmış P3 profili gömülü; `-d 0` (ICC korunur) |
| `rotated.jxl` | 64×48 → 48×64 | EXIF yönü 6 olan JPEG (q95); `--lossless_jpeg=0 -d 1` (JXL yönü 6) |
| `anim.jxl` | 64×48 | iki kareli APNG (desen, sonra düz sarı); `-d 1` |
| `hdr.jxl` | 256×32 | 16 bit geçiş; `-d 1 -x color_space=RGB_D65_202_Rel_PeQ` (BT.2100 PQ; ton eşlenir) |
| `from_jpeg.jxl` | 64×48 | desen JPEG (q95); `--lossless_jpeg=1` (kapsayıcı + `jbrd`) |

## Ses

Hepsi 1 saniye, 44.1 kHz stereo: sol 440 Hz, sağ 660 Hz, genlik 0.5. Etiketler: `title=Başlık`, `artist=Sanatçı`, `album=Albüm`, `date=2021`, `track=3/12`. Kayıpsız testlerin girişleri (WAV) testin içinde üretilir.

| Dosya | Komut (ffmpeg 9.1, kaynak `aevalsrc`) |
|---|---|
| `tone.mp3` | `-c:a libmp3lame -b:a 32k -id3v2_version 3` (LAME etiketiyle, boşluksuz) |
| `tone.m4a` | `-c:a aac -b:a 32k` (düzenleme listesi: 1024 ısınma örneği) |
| `tone.aac` | `-c:a aac -b:a 32k -f adts` (ham AAC, etiketsiz) |
| `tone.ogg` | `-c:a libvorbis -q:a 0` |
| `tone_opus.ogg` | `-c:a libopus -b:a 48k` (48 kHz'e çözülür; 16k'da libopus sesi tek kanala indiriyor) |
| `surround_opus.ogg` | 0.2 sn 440 Hz, 48 kHz 5.1: `-c:a libopus -b:a 48k -mapping_family 1` (çok kanallı Opus; bilerek reddedilir) |

## Video

Hepsi ffmpeg 9.1 (sistem derlemesi) ile `lavfi` kaynaklarından üretildi: görüntü `testsrc2`, ses `sine` (440 Hz). H.264 test dosyaları libx264 ile kodlandı; bu yalnızca test verisi üretmek içindi, programın kendisi libx264'ü (GPL) hiç kullanmaz. Hepsinde `-map_metadata -1 -fflags +bitexact -flags:v +bitexact -flags:a +bitexact`.

Ortak: `V = -f lavfi -i testsrc2=s=160x120:r=25:d=2`, `A = -f lavfi -i sine=f=440:sample_rate=44100:duration=2 -ac 2`, `X264 = -c:v libx264 -preset veryslow -crf 30 -pix_fmt yuv420p`.

| Dosya | İçerik | Komut |
|---|---|---|
| `clip.mp4` | H.264 + AAC, 160×120, 25 kare/sn, 2 sn | `V A X264 -c:a aac -b:a 48k` |
| `clip.mkv` | H.264 + AAC (MP4'e akış kopyası denemesi) | `V A X264 -c:a aac -b:a 48k` |
| `clip.ts` | `clip.mp4`, MPEG-TS kabında | `-i clip.mp4 -map 0 -c copy -f mpegts` |
| `clip.mov` | H.264 + PCM 16 bit, 22,05 kHz tek kanal (kamera MOV'u gibi) | `V -f lavfi -i sine=f=440:sample_rate=22050:duration=2 X264 -c:a pcm_s16le` |
| `clip.webm` | VP9 + Opus 48 kHz | `V (sine 48 kHz) -ac 2 -c:v libvpx-vp9 -b:v 0 -crf 45 -deadline good -cpu-used 4 -c:a libopus -b:a 32k` |
| `clip.avi` | MPEG-4 Part 2 (Xvid etiketi) + MP3 | `V A -c:v mpeg4 -vtag XVID -q:v 8 -c:a libmp3lame -b:a 64k` |
| `rotated.mp4` | `clip.mp4`, 90° döndürme bilgisiyle (display matrix) | `-display_rotation:v:0 90 -i clip.mp4 -c copy` |
| `hdr.mp4` | H.264 10 bit, BT.2020 + PQ işaretli, sessiz (HDR: kodlamada SDR'ye ton eşlenir) | `V -vf setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc -c:v libx264 -preset veryslow -crf 30 -pix_fmt yuv420p10le` |
| `audio_only.webm` | Yalnızca Opus ses, 2 sn | `-f lavfi -i sine=f=440:sample_rate=48000:duration=2 -ac 2 -c:a libopus -b:a 32k` |
| `long.mkv` | H.264, 800×120, 30 kare/sn, 32 sn, sessiz (GIF sınırları, iptal, ilerleme) | `-f lavfi -i testsrc2=s=800x120:r=30:d=32 -c:v libx264 -preset veryslow -crf 51 -pix_fmt yuv420p -g 960` |

## JPEG 2000 (taranmış PDF küçültme)

| Dosya | Boyut | Üretim |
|---|---|---|
| `scan.jp2` | 400×500 | Taranmış sayfa taklidi (kâğıt rengi, satır satır koyu izler, alt yarıda renk geçişi, gürültü, hafif bulanıklık); Pillow 12 (OpenJPEG) `quality_mode='rates', quality_layers=[6], irreversible=True`. PDF'e `JPXDecode` olarak gömülür. |

## 10 bit HEIC ve HDR

HEIC'ler libheif 1.21.2 `heif-enc` (x265 4.1), AVIF'ler libavif 1.3.0 `avifenc` (aom 3.13.1), JXL'ler libjxl 0.11.1 `cjxl` ile üretildi. Kaynak PNG'ler 16 bitlik yapay desenler (desen aşağıda).

HDR deseni (64×32, dört şerit, BT.2020 doğrusal ışık): 26 cd/m² gri (BT.2408 gri kartı), 203 cd/m² beyaz (BT.2408 HDR anma beyazı), 1000 cd/m² beyaz, BT.2020'nin saf yeşili 100 cd/m² (BT.709 dışında). PQ: BT.2100 ters EOTF; HLG: BT.2100 ters OOTF (1000 cd/m², γ 1,2) + OETF.

| Dosya | Boyut | Komut |
|---|---|---|
| `hdr_pq.heic` | 64×32 | HDR deseni, PQ; `heif-enc -q 90 -b 10 -p chroma=444 --colour_primaries 9 --transfer_characteristic 16 --matrix_coefficients 9` |
| `hdr_hlg.heic` | 64×32 | HDR deseni, HLG; aynı, `--transfer_characteristic 18` |
| `hdr_pq_vui.heic` | 64×32 | `hdr_pq.heic`'in `colr` kutusunun türü `free` yapılmış: renk tanımı yalnızca HEVC VUI'de (BT.2020, PQ) |
| `hdr_bands.avif` | 64×32 | HDR deseni, PQ; `avifenc -q 95 -y 444 -d 10 --cicp 9/16/9` (AV1 dizi başlığında renk tanımı yok: matris kapsayıcıdan alınmalı) |
| `hlg.avif` | 64×32 | HDR deseni, HLG; `avifenc -q 95 -y 444 -d 10 --cicp 9/18/9` |
| `hdr_bands.jxl` | 64×32 | HDR deseni, PQ; `cjxl -d 0.5 -x color_space=RGB_D65_202_Rel_PeQ` |
| `hlg.jxl` | 64×32 | HDR deseni, HLG; `cjxl -d 0.5 -x color_space=RGB_D65_202_Rel_HLG` |
| `tenbit_grid.heic` | 200×140 | Sol yarı (220, 30, 30), sağ yarı (30, 60, 200); `heif-enc -q 90 -b 10 -p chroma=420 --cut-tiles 64` (nclx 1/13/6) |
| `tenbit_422.heic` | 66×50 | Aynı desen; `-b 10 -p chroma=422` |
| `twelvebit.heic` | 66×50 | Aynı desen; `-b 12 -p chroma=444` |
| `tenbit_alpha.heic` | 64×48 | Aynı desen, sağ yarı tamamen saydam (16 bit RGBA PNG); `heif-enc -q 90 -b 10` |
| `tenbit_p3.heic` | 32×32 | Düz (200, 100, 50); `-q 95 -b 10 -p chroma=444 --colour_primaries 12 --transfer_characteristic 13 --matrix_coefficients 6` |
| `gainmap.avif` | 64×48 | Kazanç haritalı, taban SDR: üst yarı 0,9 gri, alt yarı kırmızı/mavi; HDR karşılığında üst yarı 4 kat parlak (BT.2020 PQ). `avifgainmaputil combine gm_sdr.png gm_hdr.png -q 90 --qgain-map 90 --cicp-base 1/13/6 --cicp-alternate 9/16/9` (libavif 1.3.0'ın libxml2'li derlemesi) |
| `gainmap_hdrbase.avif` | 64×48 | `gainmap.avif`'in tabanı ile karşılığı yer değiştirmiş (taban HDR): `avifgainmaputil swapbase -q 90` |

`crates/pf-office/tests/fixtures/ekitap-ayarsiz.txt`: `crates/pf-office/tests/ebook.rs` içinde üretilen uydurma belgelerden çıkan e-kitapların metin dökümü. `PF_GOLDEN=1 cargo test -p pf-office --test ebook` ile yenilenir.
