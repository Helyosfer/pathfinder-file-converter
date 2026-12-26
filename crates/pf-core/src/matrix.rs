//! Neyin neye dönüştüğü ve her dönüşümün başlangıç ağırlığı (0–100).
//!
//! Ağırlıklar, yaygın çevrim içi dönüştürücülerde (CloudConvert, Convertio, FreeConvert …)
//! en çok aranan dönüşümlerin elle derlenmiş sıralamasıdır. Kullanıcının kendi seçimleri bu
//! sırayı zamanla değiştirir (`rank`).

use crate::format::Format::{self, *};

type Row = (Format, &'static [(Format, u8)]);

const TABLE: &[Row] = &[
    (
        Png,
        &[
            (Jpeg, 100),
            (Webp, 85),
            (Pdf, 75),
            (Ico, 55),
            (Avif, 35),
            (Gif, 25),
            (Tiff, 15),
            (Bmp, 10),
        ],
    ),
    (
        Jpeg,
        &[
            (Png, 100),
            (Pdf, 85),
            (Webp, 75),
            (Avif, 35),
            (Ico, 25),
            (Gif, 20),
            (Tiff, 15),
            (Bmp, 10),
        ],
    ),
    (
        Webp,
        &[
            (Png, 100),
            (Jpeg, 95),
            (Gif, 45),
            (Pdf, 30),
            (Avif, 20),
            (Ico, 15),
            (Tiff, 5),
            (Bmp, 5),
        ],
    ),
    (
        Gif,
        &[
            (Png, 90),
            (Webp, 70),
            (Jpeg, 65),
            (Pdf, 15),
            (Ico, 10),
            (Bmp, 5),
            (Tiff, 5),
            (Avif, 5),
        ],
    ),
    (
        Bmp,
        &[
            (Png, 100),
            (Jpeg, 90),
            (Webp, 40),
            (Pdf, 30),
            (Ico, 20),
            (Gif, 10),
            (Tiff, 10),
            (Avif, 5),
        ],
    ),
    (
        Tiff,
        &[
            (Jpeg, 100),
            (Png, 90),
            (Pdf, 85),
            (Webp, 30),
            (Avif, 10),
            (Gif, 5),
            (Bmp, 5),
            (Ico, 5),
        ],
    ),
    (
        Ico,
        &[(Png, 100), (Jpeg, 45), (Webp, 25), (Bmp, 10), (Gif, 5)],
    ),
    // iPhone fotoğrafları: neredeyse herkes JPG ister.
    (
        Heic,
        &[
            (Jpeg, 100),
            (Png, 80),
            (Pdf, 45),
            (Webp, 40),
            (Avif, 15),
            (Tiff, 10),
            (Gif, 5),
            (Bmp, 5),
        ],
    ),
    // Çoğunlukla web'den indirilmiş resimler: her yerde açılan bir biçime çevrilir.
    (
        Avif,
        &[
            (Jpeg, 100),
            (Png, 95),
            (Webp, 45),
            (Pdf, 30),
            (Gif, 15),
            (Ico, 10),
            (Tiff, 10),
            (Bmp, 5),
        ],
    ),
    // JPEG XL: çoğunlukla web'den indirilmiş resimler; AVIF gibi her yerde açılan bir biçime
    // çevrilir. JXL yazma henüz yok.
    (
        Jxl,
        &[
            (Jpeg, 100),
            (Png, 95),
            (Webp, 50),
            (Pdf, 30),
            (Avif, 15),
            (Gif, 10),
            (Ico, 10),
            (Tiff, 10),
            (Bmp, 5),
        ],
    ),
    // Belgeleri kendi motorumuz çevirir (`pf_convert::office`, `ebook`).
    (Docx, &[(Pdf, 100), (Epub, 60)]),
    (Odt, &[(Pdf, 100), (Epub, 60)]),
    (Ods, &[(Pdf, 100)]),
    (Xlsx, &[(Pdf, 100)]),
    (Pptx, &[(Pdf, 100)]),
    (
        Svg,
        &[(Png, 100), (Pdf, 70), (Jpeg, 60), (Webp, 40), (Ico, 35)],
    ),
    (Pdf, &[(Jpeg, 100), (Png, 90), (Webp, 20)]),
    // Ses: en çok istenen her yerde çalan MP3; kayıpsız kaynaktan WAV/FLAC arası da yaygın.
    // M4A (AAC) çıktısı ffmpeg ile; öbürleri saf Rust yoldan.
    (Mp3, &[(Wav, 100), (Ogg, 35), (M4a, 30), (Flac, 30)]),
    (Wav, &[(Mp3, 100), (Flac, 60), (M4a, 40), (Ogg, 30)]),
    (Flac, &[(Mp3, 100), (Wav, 70), (M4a, 35), (Ogg, 25)]),
    (Ogg, &[(Mp3, 100), (Wav, 60), (M4a, 20), (Flac, 20)]),
    (M4a, &[(Mp3, 100), (Wav, 70), (Flac, 25), (Ogg, 15)]),
    // Altyazı: oynatıcılar ve düzenleme araçları SRT ister, web sayfaları VTT. Düz metin, içinde
    // süreler yazıyorsa çevrilir.
    (Srt, &[(Vtt, 100), (Txt, 80), (Ass, 60)]),
    (Vtt, &[(Srt, 100), (Txt, 60), (Ass, 30)]),
    (Ass, &[(Srt, 100), (Txt, 50), (Vtt, 40)]),
    (Txt, &[(Srt, 100), (Vtt, 50), (Ass, 30)]),
    // Video (ffmpeg): telefon/kamera videoları her yerde açılan MP4'e, MP4 en çok sese ve
    // GIF'e çevrilir. Videodan FLAC ve OGG çıkarma, yaygın ses hedeflerinin (MP3/M4A/WAV)
    // altında ağırlıklandırılır: günlük kullanıcı çoğu kez her yerde açılan MP3/M4A ya da
    // düzenleme için WAV seçer; kayıpsız arşiv (FLAC) ve açık kaynaklı kayıplı (OGG) ikincildir.
    (
        Mp4,
        &[
            (Mp3, 100),
            (Gif, 70),
            (Webm, 50),
            (Mov, 40),
            (M4a, 40),
            (Mkv, 30),
            (Wav, 25),
            (Avi, 10),
            (Flac, 8),
            (Ogg, 5),
        ],
    ),
    (
        Mov,
        &[
            (Mp4, 100),
            (Mp3, 50),
            (Gif, 40),
            (Webm, 30),
            (M4a, 25),
            (Mkv, 20),
            (Wav, 15),
            (Avi, 5),
            (Flac, 4),
            (Ogg, 3),
        ],
    ),
    (
        Mkv,
        &[
            (Mp4, 100),
            (Mp3, 50),
            (Webm, 30),
            (Mov, 20),
            (M4a, 20),
            (Gif, 20),
            (Wav, 10),
            (Avi, 5),
            (Flac, 4),
            (Ogg, 3),
        ],
    ),
    (
        Webm,
        &[
            (Mp4, 100),
            (Mp3, 60),
            (Gif, 50),
            (Mov, 20),
            (M4a, 20),
            (Mkv, 15),
            (Wav, 10),
            (Avi, 5),
            (Flac, 4),
            (Ogg, 3),
        ],
    ),
    // İndirilmiş film ve yayın kaydı: çoğu oynatıcı ve telefon açmaz, akışları MP4'e olduğu gibi geçer.
    (
        Ts,
        &[
            (Mp4, 100),
            (Mkv, 50),
            (Mp3, 45),
            (Mov, 20),
            (M4a, 15),
            (Webm, 15),
            (Gif, 10),
            (Wav, 10),
            (Avi, 5),
            (Flac, 4),
            (Ogg, 3),
        ],
    ),
    (
        Avi,
        &[
            (Mp4, 100),
            (Mp3, 40),
            (Mkv, 20),
            (Webm, 20),
            (Mov, 15),
            (Gif, 15),
            (M4a, 10),
            (Wav, 10),
            (Flac, 5),
            (Ogg, 4),
        ],
    ),
];

/// `from` biçiminin dönüştürülebildiği hedefler, başlangıç ağırlığıyla. Henüz desteklenmeyen
/// bir biçim için boş döner.
pub fn targets(from: Format) -> &'static [(Format, u8)] {
    TABLE
        .iter()
        .find(|(f, _)| *f == from)
        .map(|(_, t)| *t)
        .unwrap_or(&[])
}

pub fn is_supported(from: Format, to: Format) -> bool {
    targets(from).iter().any(|(t, _)| *t == to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn each_source_listed_once() {
        let mut seen = HashSet::new();
        for (f, _) in TABLE {
            assert!(seen.insert(*f), "{f:?} iki kez");
        }
    }

    #[test]
    fn rows_are_sane() {
        for (from, row) in TABLE {
            assert!(!row.is_empty(), "{from:?} hedefsiz");
            let mut seen = HashSet::new();
            for (to, w) in row.iter() {
                assert_ne!(from, to, "{from:?} kendine dönüşüyor");
                assert!(seen.insert(*to), "{from:?} → {to:?} iki kez");
                assert!(*w <= 100);
            }
        }
    }

    #[test]
    fn targets_never_include_unwritable_formats() {
        // Yazabildiğimiz biçimler; okunabilen ama yazılamayan (SVG) hedef olamaz.
        let writable = [
            Png, Jpeg, Webp, Gif, Bmp, Tiff, Ico, Avif, Pdf, Mp3, Wav, Flac, Ogg, M4a, Epub, Mp4,
            Mov, Mkv, Webm, Avi, Srt, Vtt, Ass, Txt,
        ];
        for (_, row) in TABLE {
            for (to, _) in row.iter() {
                assert!(writable.contains(to), "{to:?} yazılamaz");
            }
        }
    }

    #[test]
    fn popular_pairs_exist() {
        assert!(is_supported(Png, Jpeg));
        assert!(is_supported(Jpeg, Png));
        assert!(is_supported(Webp, Png));
        assert!(is_supported(Pdf, Jpeg));
        assert_eq!(targets(Heic)[0].0, Jpeg);
        assert!(is_supported(M4a, Mp3));
        assert!(is_supported(Flac, Mp3));
        assert!(is_supported(Mp3, M4a));
        assert!(!is_supported(M4a, M4a));
        assert_eq!(targets(Mp4)[0].0, Mp3);
        for v in [Mov, Mkv, Webm, Avi] {
            assert_eq!(targets(v)[0].0, Mp4, "{v:?}");
        }
        assert!(is_supported(Webm, Gif));
        assert_eq!(targets(Jxl)[0].0, Jpeg);
        assert_eq!(targets(Odt), targets(Docx));
        assert_eq!(targets(Ods), &[(Pdf, 100)]);
        assert_eq!(targets(Docx)[0].0, Pdf);
        assert_eq!(targets(Xlsx)[0].0, Pdf);
        assert_eq!(targets(Pptx), &[(Pdf, 100)]);
        for (from, first) in [(Srt, Vtt), (Vtt, Srt), (Ass, Srt), (Txt, Srt)] {
            assert_eq!(targets(from)[0].0, first, "{from:?}");
            assert_eq!(targets(from).len(), 3, "{from:?}");
        }
        // Eski ve öteki belge türleri henüz çevrilemiyor.
        for f in [Doc, Rtf, Epub] {
            assert!(targets(f).is_empty(), "{f:?}");
        }
    }

    #[test]
    fn video_includes_flac_and_ogg_below_common_audio() {
        for v in [Mp4, Mov, Mkv, Webm, Avi] {
            let row = targets(v);
            let weight = |f| {
                row.iter()
                    .find(|(t, _)| *t == f)
                    .map(|(_, w)| *w)
                    .unwrap_or_else(|| panic!("{v:?} satırında {f:?} yok"))
            };
            let common_min = weight(Mp3).min(weight(M4a)).min(weight(Wav));
            assert!(
                weight(Flac) < common_min,
                "{v:?}: FLAC ({}) < min(MP3,M4A,WAV) ({common_min})",
                weight(Flac)
            );
            assert!(
                weight(Ogg) < common_min,
                "{v:?}: OGG ({}) < min(MP3,M4A,WAV) ({common_min})",
                weight(Ogg)
            );
        }
    }
}
