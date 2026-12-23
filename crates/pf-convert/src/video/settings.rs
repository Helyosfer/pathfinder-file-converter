//! Kodlayıcı ayarları tek yerde. Kalite/hız dengesi ölçümle buradan ayarlanır; motorun geri
//! kalanı bu sabitlere dokunmadan çalışır. Yalnızca LGPL/BSD parçalar: libx264/libx265 ya da
//! başka bir GPL kodlayıcı asla kullanılmaz.
//!
//! Seçenek listeleri `(ad, değer)` çiftleridir; ad başındaki `-` ve akış belirteci olmadan
//! yazılır, motor `-ad:<çıkış akışı>` biçiminde ekler.

/// H.264 kodlayıcısı: Cisco OpenH264. Paketlenen ffmpeg'de yalnızca ara katman var; Cisco'nun
/// resmi ikilisi isteğe bağlı bileşen olarak çalışma anında yüklenir (`crate::openh264`).
#[cfg(not(windows))]
pub(crate) const H264_ENCODER: &str = "libopenh264";

/// OpenH264'te CRF yok. x264'ün CRF'ine en yakın davranış "QP alt sınırı + QP üst sınırı +
/// hedef bit hızı" üçlüsüyle alınıyor (`rc_mode quality`, `qmin 24`, `qmax 30`, `-b` hedef):
///
/// - Kolay ve gündelik içerikte (sabit kamera, görüntülü görüşme) QP 24'te bit hızı hedefin
///   altında kalır, kodlayıcı QP 24'te sabit çalışır: VMAF x264 CRF 23'ten −0,7…+0,1,
///   dosya 1,5–2,1 kat.
/// - Çok ayrıntılı/hareketli içerikte QP üst sınıra (30) dayanır: VMAF x264'ten −1,5…+1,4,
///   dosya 1,0–1,7 kat. Yalnızca sabit QP 24 olsaydı aynı içerik 1080p50'de 75–143 Mb/s,
///   4K50'de 255 Mb/s (x264'ün 3–4 katı) olurdu.
/// - Arada hız denetimi QP'yi 24–30 arasında hedefe göre oynatır; aynı VMAF için sabit QP'den
///   ~%9–10 çok bit harcar, kare kalitesi biraz daha dalgalanır (ağaç yakın çekimi: VMAF
///   −1,0, 1. yüzdelik −1,9; ince grenli eski şehir: +1,4, dosya 4 kat).
///
/// Hedef = genişlik × yükseklik × kare hızı × `H264_BITS_PER_PIXEL`, `H264_MIN_BITRATE`–
/// `H264_MAX_BITRATE` arasında (1080p30 ≈ 15 Mb/s, 1080p50 ≈ 25 Mb/s, 4K'da 40 Mb/s).
///
/// Ölçüm (2026-12-20): 7 gerçek kamera
/// dizisi (Xiph derf; 720p60, 1080p25, 1080p50, biri 4K50'de de) + 1 yapay, VMAF v0.6.1;
/// x264 yalnızca karşılaştırma için. Eski ayar (`rc_mode bitrate`, 0,16 bit/piksel) bu ölçümde yenik: eşit
/// VMAF için sabit QP'den hep daha çok bit istedi, zor içerikte çöktü (VMAF 56–80, x264 85–95)
/// ve kolay içerikte boşa bit harcadı (720p60 görüşme: 8,8 Mb/s, VMAF 95; QP 24'le 2,8 Mb/s,
/// 92). "Bit hızı kipi kalite kipinden iyi" gözlemi yapay 720p içeriğe aitti.
pub(crate) const H264_BITS_PER_PIXEL: f64 = 0.24;
pub(crate) const H264_MIN_BITRATE: u64 = 500_000;
pub(crate) const H264_MAX_BITRATE: u64 = 40_000_000;
/// `profile high` OpenH264'te CABAC'ı açar (varsayılan Constrained Baseline'a göre aynı
/// kalitede %6–15 küçük). `allow_skip_frames 0`: hedefe yetişmek için kare atlanmaz.
#[cfg(not(windows))]
pub(crate) const H264_OPTIONS: &[(&str, &str)] = &[
    ("profile", "high"),
    ("rc_mode", "quality"),
    ("qmin", "24"),
    ("qmax", "30"),
    ("allow_skip_frames", "0"),
];

/// Windows'ta CPU H.264: işletim sisteminin kendi yazılım kodlayıcısı (Media Foundation). Ayrı
/// bileşen indirilmez. Profil sayıyla verilir (100 = High; bu kodlayıcı adını tanımaz).
///
/// Ölçüm (2026-12-22, Ryzen 7 9700X, 1080p60 sentetik klip, 180 kare): `quality` 50/65/75 sırasıyla
/// 17/29/49 Mb/sn ve VMAF 92,3/94,0/94,8; hız yaklaşık 160 kare/sn. 65, dosya ile kalite arasındaki
/// orta nokta.
#[cfg(windows)]
pub(crate) const H264_ENCODER: &str = "h264_mf";
#[cfg(windows)]
pub(crate) const H264_OPTIONS: &[(&str, &str)] = &[
    ("profile", "100"),
    ("hw_encoding", "0"),
    ("rate_control", "quality"),
    ("quality", "65"),
];

/// Windows'un kodlayıcısı 46 pikselden kısa kenarı kabul etmez (ölçüldü: 32 hata, 46 çalışıyor).
/// Daha küçük video tam katına büyütülür; öteki sistemlerde sınır yok (1).
pub(crate) const H264_MIN_SIDE: u32 = if cfg!(windows) { 48 } else { 1 };

/// Anahtar kare aralığı (sn): ileri-geri sarma için yeterli. Ölçümde 250 karelik aralığa göre
/// dosyayı en çok %1 büyüttü (1080p25), çoğu klipte %0,3'ten az.
pub(crate) const KEYFRAME_SECONDS: f64 = 4.0;

/// VP9 (WEBM): libvpx (BSD), sabit kalite kipi (`b 0` + `crf 32`), gerçek zamanlı kipin en
/// hızlı ayarı (`deadline realtime`, `cpu-used 8`), ön bellek yok (`lag-in-frames 0`).
///
/// Ölçüm (2026-12-20, rapor yukarıdaki gibi; 8 iş parçacığı): eski ayar `deadline good`,
/// `cpu-used 4` 1080p25/30'da gerçek zamanın 1,7–2,4 katı, 1080p50'de 0,4 katı (10 sn'lik
/// kalabalık: 22,4 sn), 4K50'de 0,1 katıydı; bu ayar sırasıyla 10–13, 3,3 ve 1,0 katı. VMAF eskisiyle aynı
/// (−0,5…+0,4), dosya 1,0–1,6 kat (kolay içerikte büyük fark, zor içerikte yok); CPU 5–15
/// kat az. `cpu-used 5–6` `good` kipinde aynı çıktıyı verir (libvpx 5'te keser) ve 4'ten hızlı
/// değil. `lag-in-frames`: `good` kipinde bile çıktı bayt bayt aynı (tek geçişli sabit
/// kalitede alt-ref kullanılmıyor) ama 25 karelik ön bellek 4K'da ~350 MB tutuyordu: 4K
/// H.264/HEVC → WEBM'de en yüksek bellek 1,54/1,66 GB'tan 1,18/1,31 GB'a indi (tavan 1,5 GB).
pub(crate) const VP9_ENCODER: &str = "libvpx-vp9";
pub(crate) const VP9_OPTIONS: &[(&str, &str)] = &[
    ("b", "0"),
    ("crf", "32"),
    ("deadline", "realtime"),
    ("cpu-used", "8"),
    ("lag-in-frames", "0"),
    ("row-mt", "1"),
];

/// AVI: ffmpeg'in kendi MPEG-4 Part 2 kodlayıcısı, Xvid etiketiyle (eski oynatıcılar tanısın).
pub(crate) const MPEG4_ENCODER: &str = "mpeg4";
pub(crate) const MPEG4_OPTIONS: &[(&str, &str)] =
    &[("q", "4"), ("tag", "XVID"), ("mbd", "rd"), ("trellis", "1")];

/// AAC: ffmpeg'in kendi kodlayıcısı. İkiden çok kanal stereoya indirilir.
pub(crate) const AAC_ENCODER: &str = "aac";
pub(crate) const AAC_BITRATE_STEREO: &str = "160k";
pub(crate) const AAC_BITRATE_MONO: &str = "96k";

/// Opus (WEBM): libopus (BSD).
pub(crate) const OPUS_ENCODER: &str = "libopus";
pub(crate) const OPUS_BITRATE_STEREO: &str = "128k";
pub(crate) const OPUS_BITRATE_MONO: &str = "64k";

/// AVI sesi: AC-3, ffmpeg'in kendi kodlayıcısı (her derlemede var; MP3 için libmp3lame
/// gerekirdi). 5.1'e dek kanal korunur.
pub(crate) const AC3_ENCODER: &str = "ac3";
pub(crate) const AC3_BITRATE_STEREO: &str = "192k";
pub(crate) const AC3_BITRATE_SURROUND: &str = "448k";

/// GIF sınırları: kare hızı, uzun kenar, süre (daha uzunsa ilk 30 sn).
pub(crate) const GIF_MAX_FPS: f64 = 15.0;
pub(crate) const GIF_MAX_SIDE: u32 = 640;
pub(crate) const GIF_MAX_SECONDS: u32 = 30;
pub(crate) const GIF_PALETTEGEN: &str = "palettegen=stats_mode=diff";
pub(crate) const GIF_PALETTEUSE: &str = "paletteuse=dither=sierra2_4a:diff_mode=rectangle";

/// H.264 hedef bit hızı (bit/sn).
pub(crate) fn h264_bitrate(width: Option<u32>, height: Option<u32>, fps: Option<f64>) -> u64 {
    let w = f64::from(width.unwrap_or(1920));
    let h = f64::from(height.unwrap_or(1080));
    let fps = fps.filter(|f| *f > 0.0 && *f <= 240.0).unwrap_or(30.0);
    let b = (w * h * fps * H264_BITS_PER_PIXEL) as u64;
    b.clamp(H264_MIN_BITRATE, H264_MAX_BITRATE)
}

/// Anahtar kare aralığı (kare).
pub(crate) fn gop(fps: Option<f64>) -> u32 {
    let fps = fps.filter(|f| *f > 0.0 && *f <= 240.0).unwrap_or(30.0);
    ((fps * KEYFRAME_SECONDS).round() as u32).clamp(12, 600)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitrate_scales_with_pixels_and_is_clamped() {
        let hd = h264_bitrate(Some(1920), Some(1080), Some(30.0));
        assert!((14_500_000..15_500_000).contains(&hd), "{hd}");
        assert_eq!(
            h264_bitrate(Some(3840), Some(2160), Some(30.0)),
            H264_MAX_BITRATE
        );
        assert_eq!(
            h264_bitrate(Some(160), Some(120), Some(25.0)),
            H264_MIN_BITRATE
        );
        assert_eq!(
            h264_bitrate(Some(7680), Some(4320), Some(120.0)),
            H264_MAX_BITRATE
        );
        assert_eq!(h264_bitrate(None, None, None), hd);
        assert_eq!(gop(Some(25.0)), 100);
        assert_eq!(gop(None), 120);
    }

    fn get(list: &[(&str, &'static str)], k: &str) -> Option<&'static str> {
        list.iter().find(|(a, _)| *a == k).map(|(_, v)| *v)
    }

    #[cfg(windows)]
    #[test]
    fn system_h264_uses_software_constant_quality() {
        assert_eq!(get(H264_OPTIONS, "rate_control"), Some("quality"));
        assert_eq!(get(H264_OPTIONS, "hw_encoding"), Some("0"));
        assert_eq!(get(H264_OPTIONS, "profile"), Some("100"));
    }

    #[cfg(not(windows))]
    #[test]
    fn h264_is_qp_bounded_not_pure_bitrate() {
        // Bit hızı kipi değil: kalite kipi, QP 24–30 arası, kare atlamadan, High profil.
        assert_eq!(get(H264_OPTIONS, "rc_mode"), Some("quality"));
        assert_eq!(get(H264_OPTIONS, "profile"), Some("high"));
        assert_eq!(get(H264_OPTIONS, "allow_skip_frames"), Some("0"));
        let q = |k| get(H264_OPTIONS, k).unwrap().parse::<u32>().unwrap();
        assert_eq!((q("qmin"), q("qmax")), (24, 30));
    }

    #[test]
    fn vp9_is_fast_constant_quality_without_lookahead() {
        // Sabit kalite (b 0 + crf), gerçek zamanlı kip en hızlı ayarda, ön bellek yok (4K'da
        // bellek tavanının altında kalmak için), satır paralelliği açık.
        assert_eq!(get(VP9_OPTIONS, "b"), Some("0"));
        assert_eq!(get(VP9_OPTIONS, "crf"), Some("32"));
        assert_eq!(get(VP9_OPTIONS, "deadline"), Some("realtime"));
        assert_eq!(get(VP9_OPTIONS, "cpu-used"), Some("8"));
        assert_eq!(get(VP9_OPTIONS, "lag-in-frames"), Some("0"));
        assert_eq!(get(VP9_OPTIONS, "row-mt"), Some("1"));
    }
}
