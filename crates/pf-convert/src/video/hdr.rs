//! HDR videoyu SDR BT.709'a ton eşleme: karar ve `scale` süzgecinin renk ayarları.
//!
//! Ton eşlemeyi ffmpeg 9.1'in kendi ölçekleyicisi (libswscale'in renk yönetimi, `intent
//! perceptual`) yapar: PQ/HLG doğrusallaştırma (HLG'de BT.2100 OOTF, 1000 nit başvuru ekranı),
//! IPT uzayında algısal ton eğrisi (ST 2094-40 tarzı diz noktası, libplacebo'nun "spline"
//! eğrisinin taşınmışı), BT.2020 → BT.709 algısal gam eşleme. Ek kütüphane (zimg, libplacebo)
//! gerekmez.
//!
//! Kaynağın tepe parlaklığı: ölçekleyici onu ana ekran bilgisinden alır (yoksa PQ'da 10 000
//! nit). HDR10 dosyalarının çoğu 1000/4000 nitlik ekranda ustalanmış diye işaretlidir ama
//! içerik çoğunlukla çok daha sönüktür; o zaman eğri bütün görüntüyü gereksiz karartır
//! (libplacebo bunu kare kare tepe ölçerek önler). PQ'da bu yüzden önce anahtar karelerden
//! (en çok 64, süreye yayılmış, 640×360'a küçültülmüş) gerçek tepe ölçülür ve ffmpeg'e
//! `-mastering_display` ile kaynağın ana ekran bilgisi olarak verilir (en az 203 nit: SDR
//! beyazı; altı karartılmaz, parlatılmaz). Bütün video için tek eğri: sahneler arasında
//! titreme yok. HLG'de tepe ölçülmez: ölçekleyici HLG'nin OOTF'sini aynı değerden hesapladığı
//! için değiştirmek görüntünün tonunu bozar; BT.2100'ün 1000 nit başvurusu kullanılır.
//!
//! Dolby Vision: profil 8.x ve 7'nin taban katmanı HDR10/HLG/SDR'dir; RPU yok sayılarak taban
//! katman eşlenir (RPU yalnızca ekrana göre ince ayardır). Profil 5'in (ve uyumluluk kimliği
//! 0 olan profil 10'un) taban katmanı IPT-PQ-c2'dir: RPU'daki yeniden biçimlendirme
//! uygulanmadan renkler yanlış çıkar (yeşil/mor), ffmpeg'in CPU yolunda bunu uygulayan süzgeç
//! yok. Bunlarda `Hdr` hatası verilir.
//!
//! Süzgece giden adlar yalnızca aşağıdaki sabit listelerden seçilir; dökümden gelen metin
//! süzgeç tanımına olduğu gibi konmaz.

use std::ffi::OsString;
use std::path::Path;

use super::ffmpeg::{self, args, Job, Reporter, Stdout};
use super::probe::Stream;
use crate::write::TempFile;
use crate::ConvertError;

/// HDR aktarım işlevi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transfer {
    /// SMPTE ST 2084 (HDR10, Dolby Vision 8.1).
    Pq,
    /// ARIB STD-B67 (yayın, telefonlar; Dolby Vision 8.4).
    Hlg,
}

/// Kaynağın renk tanımı; `scale` süzgecinin `in_*` ayarları.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ToneMap {
    pub transfer: Transfer,
    pub primaries: &'static str,
    /// YCbCr matrisi; RGB kaynakta `None`.
    pub matrix: Option<&'static str>,
    pub full_range: bool,
    /// Ölçülen tepe parlaklık (nit; yalnızca PQ). `None`: dosyanın kendi bilgisi.
    pub peak: Option<u32>,
    /// Kaynağın ana ekran ana renkleri (R, G, B, beyaz; x, y), varsa. Ölçekleyici gam
    /// eşlemesinde içeriğin gamı olarak kullanır: tepe yeniden verilirken korunur.
    pub mastering_primaries: Option<[(f64, f64); 4]>,
}

/// `scale` süzgecinin tanıdığı ana renk adları (ffmpeg'in döküm adlarıyla aynı).
const PRIMARIES: &[&str] = &[
    "bt2020",
    "bt709",
    "smpte432",
    "smpte431",
    "bt470m",
    "bt470bg",
    "smpte170m",
    "smpte240m",
    "film",
    "smpte428",
    "ebu3213",
];

/// `scale` süzgecinin tanıdığı YCbCr matrisleri. Sabit parlaklıklı BT.2020 (`bt2020c`),
/// ICtCp ve IPT-C2 yok: bunlar doğru çevrilemez.
const MATRICES: &[&str] = &[
    "bt2020nc",
    "bt709",
    "bt470bg",
    "smpte170m",
    "smpte240m",
    "fcc",
];

/// Video akışı kodlanırken ton eşleme gerekiyor mu. `Ok(None)`: SDR, olduğu gibi kodlanır.
/// `Err(Hdr)`: HDR ama doğru çevrilemiyor (Dolby Vision profil 5, bilinmeyen matris).
pub(crate) fn plan(v: &Stream) -> Result<Option<ToneMap>, ConvertError> {
    let dovi = v.dovi;
    if let Some(d) = dovi {
        // IPT-PQ-c2 taban katmanı: profil 5 ya da uyumlu tabanı olmayan (kimlik 0) profil 10.
        if d.profile == Some(5) || d.compat == Some(0) {
            return Err(ConvertError::Hdr);
        }
    }
    let transfer = match v.color.transfer.as_deref() {
        Some("smpte2084") => Transfer::Pq,
        Some("arib-std-b67") => Transfer::Hlg,
        // Taban katman kendi aktarımını söylüyorsa ona uyulur (8.2/9: SDR taban).
        Some(_) => return Ok(None),
        None => match dovi {
            None => return Ok(None),
            Some(d) => match d.compat {
                Some(1 | 6) => Transfer::Pq,
                Some(4) => Transfer::Hlg,
                Some(2) => return Ok(None),
                // Renk etiketi de uyumluluk kimliği de yok: tabanın ne olduğu bilinemez.
                _ => return Err(ConvertError::Hdr),
            },
        },
    };
    let primaries = match v.color.primaries.as_deref() {
        None => "bt2020",
        Some(p) => PRIMARIES
            .iter()
            .find(|x| **x == p)
            .copied()
            .ok_or(ConvertError::Hdr)?,
    };
    let matrix = match v.color.matrix.as_deref() {
        None => Some("bt2020nc"),
        Some("gbr") => None,
        Some(m) => Some(
            MATRICES
                .iter()
                .find(|x| **x == m)
                .copied()
                .ok_or(ConvertError::Hdr)?,
        ),
    };
    Ok(Some(ToneMap {
        transfer,
        primaries,
        matrix,
        full_range: v.color.range.as_deref() == Some("pc"),
        peak: None,
        mastering_primaries: None,
    }))
}

/// Ton eşleme kararı ve PQ'da tepe ölçümü (ilerleme `range` aralığında). `input`: kaynağın
/// giriş seçenekleri (`-i` dahil). Ölçüm başarısız olursa (bozuk kare vb.) dosyanın kendi
/// bilgisiyle devam edilir; iptal iptaldir.
pub(crate) fn prepare(
    bin: &Path,
    input: &[OsString],
    v: &Stream,
    duration: Option<f64>,
    rep: &Reporter<'_>,
    dir: &Path,
) -> Result<Option<ToneMap>, ConvertError> {
    let Some(mut tm) = plan(v)? else {
        return Ok(None);
    };
    if tm.transfer == Transfer::Pq {
        let meta = source_mastering(bin, input, v, rep)?;
        let measured = match measure_peak(bin, input, v, &tm, duration, rep, dir) {
            Ok(p) => p,
            Err(ConvertError::Cancelled) => return Err(ConvertError::Cancelled),
            Err(_) => None,
        };
        tm.peak = decide_peak(measured, &meta);
        tm.mastering_primaries = meta.primaries.filter(plausible);
    }
    Ok(Some(tm))
}

/// Ölçekleyiciye verilecek tepe (`None`: dosyanın bilgisine dokunulmaz).
///
/// - Dosyanın ana ekran bilgisi varsa ölçüm onu aşamaz (ondan parlak içerik ustalama
///   ekranında da kırpılmıştı; libplacebo da böyle yapar); ölçüm ona yakınsa (%90'ı) bilgi
///   olduğu gibi kalır. Alt sınır SDR beyazı.
/// - Bilgi bozuksa (tepe 100–10 000 nit dışında, ana renkler üçgen değil) ölçekleyici onu
///   olduğu gibi kullanır ve görüntü kararır ya da renkler bozulur (ör. SVT-AV1'e yanlış
///   biçimde verilmiş bilgi: `max_luminance=-6777216`, bütün ana renkler (1, 1)): o zaman
///   her durumda yeniden verilir; ölçüm de yoksa 1000 nit.
fn decide_peak(measured: Option<f64>, meta: &Mastering) -> Option<u32> {
    let max = meta
        .max_luminance
        .filter(|m| (100.0..=10_000.0).contains(m));
    let broken = (meta.max_luminance.is_some() && max.is_none())
        || meta.primaries.is_some_and(|p| !plausible(&p));
    let Some(p) = measured else {
        return broken.then_some(1000);
    };
    let mut p = p.clamp(SDR_WHITE, 10_000.0);
    if let Some(m) = max {
        if p >= 0.9 * m && !broken {
            return None;
        }
        p = p.min(m);
    }
    Some(p.round() as u32)
}

/// Ana renkler (R, G, B, beyaz) gerçek bir renk üçgeni mi: her nokta renklilik
/// diyagramının içinde, üçgenin alanı anlamlı, beyaz üçgenin içinde.
fn plausible(p: &[(f64, f64); 4]) -> bool {
    let inside = |&(x, y): &(f64, f64)| x > 0.0 && y > 0.0 && x + y <= 1.0 + 1e-6;
    if !p.iter().all(inside) {
        return false;
    }
    let [r, g, b, w] = *p;
    let cross = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
        (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
    };
    let area = cross(r, g, b);
    // BT.709'un alanı ~0,11 (yönlü alanın iki katı ~0,22); sıfıra yakınsa üçgen yok.
    if area.abs() < 0.05 {
        return false;
    }
    let s = area.signum();
    [cross(r, g, w), cross(g, b, w), cross(b, r, w)]
        .iter()
        .all(|c| c * s > 0.0)
}

/// Kaynağın HDR10 ana ekran bilgisi (kapta ya da bitstream'de; ilk karenin yan verisi).
#[derive(Debug, Default, Clone, PartialEq)]
struct Mastering {
    primaries: Option<[(f64, f64); 4]>,
    max_luminance: Option<f64>,
}

/// İlk kareyi çözüp yan verisini `showinfo` ile okur. Okunamazsa boş.
fn source_mastering(
    bin: &Path,
    input: &[OsString],
    v: &Stream,
    rep: &Reporter<'_>,
) -> Result<Mastering, ConvertError> {
    let mut a = input.to_vec();
    a.extend(args([
        "-map".to_string(),
        format!("0:{}", v.index),
        "-frames:v".to_string(),
        "1".to_string(),
        "-vf".to_string(),
        "showinfo".to_string(),
        "-f".to_string(),
        "null".to_string(),
        "-".to_string(),
    ]));
    let log = ffmpeg::probe(bin, &a, rep.control())?;
    Ok(parse_mastering(&log))
}

/// `… Mastering display metadata: has_primaries:1 has_luminance:1 r(0.6800,0.3200)
/// g(0.2650,0.6900) b(0.1500 0.0600) wp(0.3127, 0.3290) min_luminance=0.000100,
/// max_luminance=1000.000000` (ffmpeg'in `showinfo` satırı; ilki alınır).
fn parse_mastering(log: &str) -> Mastering {
    let mut m = Mastering::default();
    let Some(line) = log
        .lines()
        .find_map(|l| l.split_once("Mastering display metadata:").map(|x| x.1))
    else {
        return m;
    };
    let pair = |key: &str| -> Option<(f64, f64)> {
        let rest = line.split_once(&format!(" {key}("))?.1;
        let inner = rest.split_once(')')?.0;
        let mut it = inner
            .split([',', ' '])
            .filter(|x| !x.is_empty())
            .map(|x| x.parse::<f64>().ok());
        // Aralık burada değil `plausible`'da denetlenir: bozuk değer bozuk bilgi sayılsın.
        Some((it.next()??, it.next()??))
    };
    if line.contains("has_primaries:1") {
        if let (Some(r), Some(g), Some(b), Some(w)) = (pair("r"), pair("g"), pair("b"), pair("wp"))
        {
            m.primaries = Some([r, g, b, w]);
        }
    }
    if line.contains("has_luminance:1") {
        m.max_luminance = line
            .split_once("max_luminance=")
            .and_then(|x| x.1.split([',', ' ']).next())
            .and_then(|x| x.trim().parse::<f64>().ok())
            .filter(|x| x.is_finite() && *x > 0.0);
    }
    m
}

/// Çözücü iş parçacığı sınırı: HDR kaynakta (`ToneMap::input_opts`, tepe ölçümü) ve büyük
/// çözünürlüklü her kodlamada (`video::decode_opts`).
pub(crate) const DECODE_THREADS: &str = "4";

/// D65 beyaz noktası (x, y).
const D65: (f64, f64) = (0.3127, 0.329);

/// BT.2408'in HDR'deki SDR başvuru beyazı (nit); ölçekleyicinin SDR hedef tepesi de bu.
const SDR_WHITE: f64 = 203.0;
/// Ölçüm karesi (en-boy oranı önemsiz: yalnızca parlaklık). 4K'da her nokta ~6×6 pikselin
/// ortalaması: tek tük gürültü ve sıcak piksel tepe sayılmaz, küçük parlak yansımalar sayılır.
const SCAN_W: usize = 640;
const SCAN_H: usize = 360;
const SCAN_FRAMES: u32 = 64;
/// Bu kadar kareye kadar (60 kare/sn'de 30 sn) bütün kareler çözülür, aralarından
/// `SCAN_FRAMES` tanesi seçilir; daha uzun videoda yalnızca anahtar kareler çözülür. Anahtar
/// kare atlayamayan çözücülerde (VP9, ProRes, MPEG-4 …) uzun videoda tepe ölçülmez.
const SCAN_MAX_DECODED: f64 = 1800.0;

/// Gerçek tepe: süreye yayılmış en çok `SCAN_FRAMES` kare (kısa videoda bütün kareler
/// arasından; uzunda H.264/HEVC/AV1'in yalnızca anahtar kareleri: `-skip_frame nokey`,
/// MP4/MOV'da ayrıca `-discard nokey`), alan ortalamasıyla `SCAN_W`×`SCAN_H`'ye küçültülür,
/// ffmpeg içinde en büyük bileşen (maxRGB, PQ kodlu, 16 bit gri) çıkarılıp ara dosyaya yazılır;
/// en büyük değer nite çevrilir. Kısa klipte tek bir anahtar kare (4 sn'lik 4K klip) tepeyi
/// 5 kat küçük ölçebiliyordu.
/// libplacebo'nun tepe ölçümü de (varsayılan yüzdelik 100) en parlak noktaya bakar; ölçümde
/// %99,95/%99,99 yüzdelikler parlak yansımaları kaçırıp sahneyi kırptı (rapora bkz.).
/// Kare yoksa ya da ölçüm çok pahalıysa `None`.
fn measure_peak(
    bin: &Path,
    input: &[OsString],
    v: &Stream,
    tm: &ToneMap,
    duration: Option<f64>,
    rep: &Reporter<'_>,
    dir: &Path,
) -> Result<Option<f64>, ConvertError> {
    let short = duration
        .zip(v.fps)
        .is_some_and(|(d, f)| d * f <= SCAN_MAX_DECODED);
    let mut a = args(["-threads", DECODE_THREADS]);
    if !short {
        if !matches!(v.codec.as_str(), "h264" | "hevc" | "av1") {
            return Ok(None);
        }
        a.extend(args(["-skip_frame", "nokey", "-discard", "nokey"]));
    }
    let step = duration.map_or(1.0, |d| d / f64::from(SCAN_FRAMES));
    a.extend(input.iter().cloned());
    a.extend(args([
        "-filter_complex".to_string(),
        format!(
            "[0:{}]select='isnan(prev_selected_t)+gte(t-prev_selected_t,{step:.3})',\
             scale=w={SCAN_W}:h={SCAN_H}:flags=area:{}in_range={}:out_range=pc,format=gbrp16le,\
             extractplanes=g+b+r[g][b][r];[g][b]blend=all_mode=lighten[gb];\
             [gb][r]blend=all_mode=lighten,format=gray16le[o]",
            v.index,
            tm.matrix
                .map_or(String::new(), |m| format!("in_color_matrix={m}:")),
            if tm.full_range { "pc" } else { "tv" },
        ),
        "-map".to_string(),
        "[o]".to_string(),
        "-frames:v".to_string(),
        SCAN_FRAMES.to_string(),
        "-fps_mode".to_string(),
        "passthrough".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-f".to_string(),
        "rawvideo".to_string(),
    ]));
    let tmp = TempFile::create(dir)?;
    a.push(ffmpeg::file_arg(tmp.path())?);
    ffmpeg::run(
        bin,
        Job {
            args: a,
            stdout: Stdout::Progress,
            stdin: None,
            range: (0.05, 0.1),
            duration,
            h264: None,
        },
        rep,
    )?;
    let data = std::fs::read(tmp.path()).map_err(|_| ConvertError::Read)?;
    Ok(peak_of(&data))
}

/// Ham `gray16le` maxRGB karelerinin (SCAN_W × SCAN_H) en parlak noktası (nit). Yarım kare
/// sayılmaz.
fn peak_of(data: &[u8]) -> Option<f64> {
    let frame = SCAN_W * SCAN_H * 2;
    data.chunks_exact(frame)
        .map(|f| {
            f.as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_le_bytes(*p))
                .max()
                .unwrap_or(0)
        })
        .max()
        .map(|m| pq_eotf(f64::from(m) / 65535.0))
}

/// SMPTE ST 2084 EOTF: PQ kodu (0–1) → nit.
fn pq_eotf(e: f64) -> f64 {
    const M1: f64 = 2610.0 / 16384.0;
    const M2: f64 = 2523.0 / 4096.0 * 128.0;
    const C1: f64 = 3424.0 / 4096.0;
    const C2: f64 = 2413.0 / 4096.0 * 32.0;
    const C3: f64 = 2392.0 / 4096.0 * 32.0;
    let p = e.clamp(0.0, 1.0).powf(1.0 / M2);
    10_000.0 * ((p - C1).max(0.0) / (C2 - C3 * p)).powf(1.0 / M1)
}

impl ToneMap {
    /// Kaynağın giriş seçenekleri (`-i`'den önce).
    ///
    /// - Çözücü en çok `DECODE_THREADS` iş parçacığıyla: ton eşleme kodlamadan yavaş olduğu
    ///   için çözücünün kare iş parçacıkları (varsayılan çekirdek sayısı + 1) önde çözülmüş
    ///   kareleri bellekte biriktiriyordu. 4K 10 bit HEVC → WEBM'de tepe bellek 1,79 GB'tan
    ///   1,27 GB'a indi (proje tavanı 1,5 GB), süre değişmedi (darboğaz eşleme ve kodlama).
    /// - Ölçülen tepe, ana ekran bilgisi olarak (dosyadakini geçersiz kılar). Ana renkler
    ///   dosyanınki, yoksa kabınki; beyaz D65; birimler ffmpeg'in (renklilik 1/50000,
    ///   parlaklık 1/10000 nit).
    pub(crate) fn input_opts(&self, stream: usize) -> Vec<OsString> {
        let mut a = args(["-threads", DECODE_THREADS]);
        let Some(peak) = self.peak else {
            return a;
        };
        let [r, g, b, wp] = self.mastering_primaries.unwrap_or(match self.primaries {
            "bt709" => [(0.64, 0.33), (0.30, 0.60), (0.15, 0.06), D65],
            "smpte432" => [(0.68, 0.32), (0.265, 0.69), (0.15, 0.06), D65],
            "smpte431" => [(0.68, 0.32), (0.265, 0.69), (0.15, 0.06), (0.314, 0.351)],
            _ => [(0.708, 0.292), (0.17, 0.797), (0.131, 0.046), D65],
        });
        let c = |(x, y): (f64, f64)| {
            let q = |v: f64| (v.clamp(0.0, 1.0) * 50_000.0).round() as u32;
            format!("{},{}", q(x), q(y))
        };
        a.extend(args([
            format!("-mastering_display:{stream}"),
            format!(
                "G({})B({})R({})WP({})L({},1)",
                c(g),
                c(b),
                c(r),
                c(wp),
                u64::from(peak) * 10_000
            ),
        ]));
        a
    }

    /// `scale` süzgecine eklenecek renk ayarları (başında `:` yok). Kaynak açıkça verilir
    /// (kareye etiket yazılmamış Dolby Vision tabanı da doğru okunsun; kaynak ile hedef
    /// farklı verilince süzgeç HDR yan verisini, ör. ana ekran bilgisini çıktıdan siler).
    /// `ycbcr`: çıktı YCbCr mi (video kodlayıcıları) yoksa RGB mi (GIF paleti); RGB'de matris
    /// ve aralık anlamsızdır, verilmez.
    pub(crate) fn scale_opts(&self, ycbcr: bool) -> String {
        let mut s = String::new();
        if let Some(m) = self.matrix {
            s.push_str(&format!("in_color_matrix={m}:"));
        }
        s.push_str(&format!(
            "in_range={}:in_primaries={}:in_transfer={}:",
            if self.full_range { "pc" } else { "tv" },
            self.primaries,
            match self.transfer {
                Transfer::Pq => "smpte2084",
                Transfer::Hlg => "arib-std-b67",
            }
        ));
        if ycbcr {
            s.push_str("out_color_matrix=bt709:out_range=tv:");
        }
        s.push_str("out_primaries=bt709:out_transfer=bt709:intent=perceptual");
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::probe::{Color, Dovi, Kind};

    fn video(m: &str, p: &str, t: &str, dovi: Option<(Option<u8>, Option<u8>)>) -> Stream {
        let o = |s: &str| (!s.is_empty()).then(|| s.to_string());
        Stream {
            index: 0,
            id: None,
            kind: Kind::Video,
            codec: "hevc".into(),
            attached_pic: false,
            default: true,
            language: None,
            width: Some(1920),
            height: Some(1080),
            fps: Some(25.0),
            channels: None,
            sample_fmt: None,
            color: Color {
                range: Some("tv".into()),
                matrix: o(m),
                primaries: o(p),
                transfer: o(t),
            },
            dovi: dovi.map(|(profile, compat)| Dovi { profile, compat }),
            interlaced: false,
            start: 0.0,
        }
    }

    fn tm(transfer: Transfer, primaries: &'static str) -> Option<ToneMap> {
        Some(ToneMap {
            transfer,
            primaries,
            matrix: Some("bt2020nc"),
            full_range: false,
            peak: None,
            mastering_primaries: None,
        })
    }

    #[test]
    fn sdr_is_left_alone() {
        assert_eq!(plan(&video("bt709", "bt709", "bt709", None)), Ok(None));
        assert_eq!(plan(&video("", "", "", None)), Ok(None));
        // 10 bit SDR BT.2020.
        assert_eq!(
            plan(&video("bt2020nc", "bt2020", "bt2020-10", None)),
            Ok(None)
        );
    }

    #[test]
    fn pq_and_hlg_are_tone_mapped() {
        let pq = video("bt2020nc", "bt2020", "smpte2084", None);
        assert_eq!(plan(&pq), Ok(tm(Transfer::Pq, "bt2020")));
        let hlg = video("bt2020nc", "bt2020", "arib-std-b67", None);
        assert_eq!(plan(&hlg), Ok(tm(Transfer::Hlg, "bt2020")));
        // Etiketsiz ana renk ve matris: HDR'de BT.2020 varsayılır.
        assert_eq!(
            plan(&video("", "", "smpte2084", None)),
            Ok(tm(Transfer::Pq, "bt2020"))
        );
        // P3 ana renkli PQ (sinema ustaları).
        assert_eq!(
            plan(&video("bt2020nc", "smpte432", "smpte2084", None)),
            Ok(tm(Transfer::Pq, "smpte432"))
        );
    }

    #[test]
    fn dolby_vision_profiles() {
        // 8.1 (HDR10 tabanı) ve 8.4 (HLG tabanı), etiketli ya da etiketsiz.
        let p81 = video("bt2020nc", "bt2020", "smpte2084", Some((Some(8), Some(1))));
        assert_eq!(plan(&p81), Ok(tm(Transfer::Pq, "bt2020")));
        let p81_bare = video("", "", "", Some((Some(8), Some(1))));
        assert_eq!(plan(&p81_bare), Ok(tm(Transfer::Pq, "bt2020")));
        let p84 = video("", "", "", Some((Some(8), Some(4))));
        assert_eq!(plan(&p84), Ok(tm(Transfer::Hlg, "bt2020")));
        // 7 (UHD Blu-ray, kimlik 6): taban HDR10.
        let p7 = video("", "", "", Some((Some(7), Some(6))));
        assert_eq!(plan(&p7), Ok(tm(Transfer::Pq, "bt2020")));
        // 8.2 / 9: SDR taban.
        let p82 = video("bt709", "bt709", "bt709", Some((Some(8), Some(2))));
        assert_eq!(plan(&p82), Ok(None));
        assert_eq!(plan(&video("", "", "", Some((Some(9), Some(2))))), Ok(None));
        // 5 ve 10.0: IPT-PQ-c2; etiket PQ dese bile.
        for v in [
            video("", "", "", Some((Some(5), Some(0)))),
            video("bt2020nc", "bt2020", "smpte2084", Some((Some(5), None))),
            video("", "", "", Some((Some(10), Some(0)))),
        ] {
            assert_eq!(plan(&v), Err(ConvertError::Hdr), "{:?}", v.dovi);
        }
        // Çift katmanlı grup, kayıt ve etiket yok: bilinemez.
        assert_eq!(
            plan(&video("", "", "", Some((None, None)))),
            Err(ConvertError::Hdr)
        );
        // Grup içinde ama taban PQ etiketli.
        assert_eq!(
            plan(&video(
                "bt2020nc",
                "bt2020",
                "smpte2084",
                Some((None, None))
            )),
            Ok(tm(Transfer::Pq, "bt2020"))
        );
    }

    #[test]
    fn unconvertible_color_is_rejected() {
        for m in ["ictcp", "bt2020c", "ipt-c2", "garip"] {
            assert_eq!(
                plan(&video(m, "bt2020", "smpte2084", None)),
                Err(ConvertError::Hdr),
                "{m}"
            );
        }
        assert_eq!(
            plan(&video("bt2020nc", "garip", "smpte2084", None)),
            Err(ConvertError::Hdr)
        );
        // RGB kaynak: matris verilmez.
        let mut v = video("gbr", "bt2020", "smpte2084", None);
        v.color.range = Some("pc".into());
        let t = plan(&v).unwrap().unwrap();
        assert_eq!(t.matrix, None);
        assert!(t.full_range);
        assert!(!t.scale_opts(true).contains("in_color_matrix"));
    }

    #[test]
    fn scale_options() {
        let t = tm(Transfer::Hlg, "bt2020").unwrap();
        assert_eq!(
            t.scale_opts(true),
            "in_color_matrix=bt2020nc:in_range=tv:in_primaries=bt2020:in_transfer=arib-std-b67:\
             out_color_matrix=bt709:out_range=tv:out_primaries=bt709:out_transfer=bt709:\
             intent=perceptual"
        );
        assert_eq!(
            t.scale_opts(false),
            "in_color_matrix=bt2020nc:in_range=tv:in_primaries=bt2020:in_transfer=arib-std-b67:\
             out_primaries=bt709:out_transfer=bt709:intent=perceptual"
        );
    }

    #[test]
    fn measured_peak_becomes_mastering_display() {
        let mut t = tm(Transfer::Pq, "smpte432").unwrap();
        // Tepe yoksa yalnızca çözücü iş parçacığı sınırı.
        assert_eq!(t.input_opts(0), ["-threads", "4"]);
        t.peak = Some(951);
        let a: Vec<String> = t
            .input_opts(2)
            .into_iter()
            .map(|s| s.into_string().unwrap())
            .collect();
        assert_eq!(
            a,
            [
                "-threads",
                "4",
                "-mastering_display:2",
                "G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(9510000,1)"
            ]
        );
    }

    #[test]
    fn pq_curve() {
        assert!(pq_eotf(0.0) < 1e-9);
        assert!((pq_eotf(1.0) - 10_000.0).abs() < 1e-6);
        // 203 nit ≈ 0,58; 1000 nit ≈ 0,75 (BT.2408 tablosu).
        assert!((pq_eotf(0.5807) - 203.0).abs() < 1.0, "{}", pq_eotf(0.5807));
        assert!(
            (pq_eotf(0.7518) - 1000.0).abs() < 5.0,
            "{}",
            pq_eotf(0.7518)
        );
    }

    fn frame(fill: impl Fn(usize) -> u16) -> Vec<u8> {
        (0..SCAN_W * SCAN_H)
            .flat_map(|i| fill(i).to_le_bytes())
            .collect()
    }

    #[test]
    fn peak_is_the_brightest_point_of_the_brightest_frame() {
        assert_eq!(peak_of(&[]), None);
        // ~100 nit gri (PQ 0,51) ve bir nokta 1000 nit (PQ 0,75).
        let grey = (0.51 * 65535.0) as u16;
        let a = frame(|_| grey);
        let p = peak_of(&a).unwrap();
        assert!((90.0..115.0).contains(&p), "{p}");
        let b = frame(|i| {
            if i == 7 {
                (0.7518 * 65535.0) as u16
            } else {
                grey
            }
        });
        let mut both = a.clone();
        both.extend(&b);
        let p = peak_of(&both).unwrap();
        assert!((990.0..1010.0).contains(&p), "{p}");
        // Yarım kare yok sayılır.
        both.extend(&[255; 100]);
        assert_eq!(peak_of(&both), Some(p));
    }

    #[test]
    fn mastering_line_and_peak_decision() {
        let log = "[Parsed_showinfo_0 @ 0x1]   side data - Mastering display metadata: has_primaries:1 has_luminance:1 r(0.6800,0.3200) g(0.2650,0.6900) b(0.1500 0.0600) wp(0.3127, 0.3290) min_luminance=0.000100, max_luminance=4000.000000\n";
        let m = parse_mastering(log);
        assert_eq!(
            m.primaries,
            Some([(0.68, 0.32), (0.265, 0.69), (0.15, 0.06), (0.3127, 0.329)])
        );
        assert_eq!(m.max_luminance, Some(4000.0));
        assert_eq!(parse_mastering("yok"), Mastering::default());
        let lum_only = "Mastering display metadata: has_primaries:0 has_luminance:1 r(0.0000,0.0000) g(0.0000,0.0000) b(0.0000 0.0000) wp(0.0000, 0.0000) min_luminance=0.000000, max_luminance=1000.000000";
        assert_eq!(
            parse_mastering(lum_only),
            Mastering {
                primaries: None,
                max_luminance: Some(1000.0)
            }
        );
        let meta = |max: Option<f64>| Mastering {
            primaries: Some([(0.68, 0.32), (0.265, 0.69), (0.15, 0.06), (0.3127, 0.329)]),
            max_luminance: max,
        };
        let none = Mastering::default();
        // Ölçüm yok: dosyanınki. Bilgi yok: ölçülen (alt sınır 203).
        assert_eq!(decide_peak(None, &meta(Some(1000.0))), None);
        assert_eq!(decide_peak(None, &none), None);
        assert_eq!(decide_peak(Some(128.0), &none), Some(203));
        assert_eq!(decide_peak(Some(640.4), &none), Some(640));
        assert_eq!(decide_peak(Some(20_000.0), &none), Some(10_000));
        // Dosyanınkine yakın: dokunulmaz; çok altında: ölçülen; üstünde: dosyanınki.
        assert_eq!(decide_peak(Some(951.0), &meta(Some(1000.0))), None);
        assert_eq!(decide_peak(Some(339.0), &meta(Some(4000.0))), Some(339));
        assert_eq!(decide_peak(Some(3000.0), &meta(Some(1000.0))), None);
        // Bozuk bilgi her durumda değiştirilir.
        let garbage = Mastering {
            primaries: Some([(1.0, 1.0); 4]),
            max_luminance: Some(-6_777_216.0),
        };
        assert_eq!(decide_peak(Some(6126.0), &garbage), Some(6126));
        assert_eq!(decide_peak(None, &garbage), Some(1000));
        assert_eq!(decide_peak(None, &meta(Some(10_000_000.0))), Some(1000));
        let bad_prim = Mastering {
            primaries: Some([(0.3, 0.3); 4]),
            max_luminance: Some(1000.0),
        };
        assert_eq!(decide_peak(Some(990.0), &bad_prim), Some(990));
    }

    #[test]
    fn primaries_must_form_a_triangle_around_white() {
        let p3 = [(0.68, 0.32), (0.265, 0.69), (0.15, 0.06), (0.3127, 0.329)];
        let bt2020 = [
            (0.708, 0.292),
            (0.17, 0.797),
            (0.131, 0.046),
            (0.3127, 0.329),
        ];
        assert!(plausible(&p3));
        assert!(plausible(&bt2020));
        // Sıra ters (saat yönü) olsa da.
        assert!(plausible(&[p3[2], p3[1], p3[0], p3[3]]));
        assert!(!plausible(&[(1.0, 1.0); 4]));
        assert!(!plausible(&[(0.0, 0.0); 4]));
        // Beyaz üçgenin dışında.
        assert!(!plausible(&[p3[0], p3[1], p3[2], (0.7, 0.25)]));
        // Çok ince üçgen.
        assert!(!plausible(&[
            (0.3, 0.3),
            (0.31, 0.31),
            (0.32, 0.3),
            (0.31, 0.305)
        ]));
    }
}
