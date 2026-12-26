use serde::Serialize;

use crate::format::{Format, Kind};
use crate::matrix::targets;

/// Büyük düğme olarak gösterilen öneri sayısı; kalanlar "Diğer" menüsüne gider.
pub const TOP_COUNT: usize = 3;

/// Kullanıcının bir dönüşümü bir kez seçmesinin puana katkısı. Hazır sıralamadaki farklar
/// 5–30 puan arasında olduğundan bir iki seçim sırayı değiştirmeye yeter.
const POINTS_PER_USE: f64 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub format: Format,
    pub label: &'static str,
    pub top: bool,
}

/// `from` için hedefleri sıralar. `usage(from, to)` o dönüşümün zamanla sönümlenmiş kullanım
/// sayısıdır (hiç kullanılmadıysa 0). Eşitlikte tablodaki sıra korunur.
pub fn rank(from: Format, usage: impl Fn(Format, Format) -> f64) -> Vec<Suggestion> {
    let mut scored: Vec<(Format, f64)> = targets(from)
        .iter()
        .map(|&(to, w)| (to, f64::from(w) + POINTS_PER_USE * usage(from, to).max(0.0)))
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored
        .into_iter()
        .enumerate()
        .map(|(i, (format, _))| Suggestion {
            format,
            label: format.label(),
            top: i < TOP_COUNT,
        })
        .collect()
}

/// Sesi olmayan videonun önerileri: ses biçimleri sona iner. Silinmezler; birlikte çevrilen
/// dosyalardan biri sessizse öbürleri için yine seçilebilsin.
pub fn silent(mut s: Vec<Suggestion>) -> Vec<Suggestion> {
    s.sort_by_key(|s| s.format.kind() == Kind::Audio);
    for (i, s) in s.iter_mut().enumerate() {
        s.top = i < TOP_COUNT;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use Format::*;

    fn formats(s: &[Suggestion]) -> Vec<Format> {
        s.iter().map(|s| s.format).collect()
    }

    #[test]
    fn default_order_follows_table() {
        let s = rank(Png, |_, _| 0.0);
        assert_eq!(&formats(&s)[..3], &[Jpeg, Webp, Pdf]);
        assert_eq!(s.iter().filter(|s| s.top).count(), TOP_COUNT);
        assert!(s[0].top && s[2].top && !s[3].top);
        assert_eq!(s[0].label, "JPG");
    }

    #[test]
    fn a_silent_video_is_not_offered_sound_first() {
        // En çok MP3 seçen kullanıcıda da: sessiz videodan ses çıkmaz.
        let s = rank(Mp4, |_, t| if t == Mp3 { 9.0 } else { 0.0 });
        assert_eq!(s[0].format, Mp3);
        let q = silent(s.clone());
        assert_eq!(formats(&q)[..5], [Gif, Webm, Mov, Mkv, Avi]);
        // Ses biçimleri listenin sonunda, kendi sıralarıyla kalır.
        assert_eq!(formats(&q)[5..], [Mp3, M4a, Wav, Flac, Ogg]);
        assert_eq!(q.iter().filter(|s| s.top).count(), TOP_COUNT);
        assert!(q[..TOP_COUNT].iter().all(|s| s.top));
    }

    #[test]
    fn usage_moves_a_target_up() {
        let s = rank(Png, |f, t| if (f, t) == (Png, Ico) { 2.0 } else { 0.0 });
        assert_eq!(&formats(&s)[..3], &[Ico, Jpeg, Webp]);
    }

    #[test]
    fn usage_of_other_sources_is_ignored() {
        let s = rank(Png, |f, t| if (f, t) == (Jpeg, Ico) { 9.0 } else { 0.0 });
        assert_eq!(s[0].format, Jpeg);
    }

    #[test]
    fn unsupported_source_has_no_suggestions() {
        assert!(rank(Rtf, |_, _| 0.0).is_empty());
    }

    #[test]
    fn short_lists_mark_all_as_top() {
        let s = rank(Pdf, |_, _| 0.0);
        assert_eq!(s.len(), 3);
        assert!(s.iter().all(|s| s.top));
    }
}
