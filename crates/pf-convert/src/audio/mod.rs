//! Ses dönüştürme.
//!
//! Çözme symphonia ile (MP3, AAC/M4A, ALAC, FLAC, WAV, AIFF, OGG Vorbis; MP4/MOV/MKV
//! içindeki ses). Kodlama: WAV (`hound`), FLAC (`flacenc`), MP3 (LAME), OGG Vorbis (aoTuV).
//!
//! Dosya bütünüyle belleğe alınmaz: çözücüden gelen her parça hemen kodlayıcıya verilir,
//! çıktı geçici dosyaya akar. Örnekler arada 32 bitlik tam sayı olarak taşınır; böylece
//! 16 ve 24 bitlik kayıpsız kaynaklar (FLAC, WAV) bit bit korunur.

mod decode;
mod flac;
mod mp3;
mod mp4_edit;
mod tags;
mod vorbis;
mod wav;

use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant};

use pf_core::Format;
use symphonia::core::audio::{Channels, Position};

use crate::write::StreamFile;
use crate::{Control, ConvertError, Output};

/// Kodlayıcı arayüzü. Örnekler kanallar arası serpiştirilmiş, tam ölçekli 32 bit
/// (`i32::MIN..=i32::MAX` = -1..1).
trait Encoder {
    /// Biçim kaynağın kanallarını taşıyamadığı için birleştiriliyor mu.
    fn merges_channels(&self) -> bool {
        false
    }
    fn write(&mut self, samples: &[i32]) -> Result<(), ConvertError>;
    fn finish(self: Box<Self>) -> Result<(), ConvertError>;
}

/// `keep_metadata` yoksa (varsayılan) etiketler ve kapak çıktıya yazılmaz; kanal düzeni kalır.
pub(crate) fn convert(
    src: &Path,
    to: Format,
    ctl: &Control<'_>,
    dir: &Path,
    stem: &OsStr,
    keep_metadata: bool,
) -> Result<Output, ConvertError> {
    let mut input = decode::Input::open(src)?;
    let pictures = input.info.tags.pictures;
    // WAV'da şarkı bilgisinin yeri yok.
    let song = input.info.tags.song_details() && (!keep_metadata || to == Format::Wav);
    if !keep_metadata {
        input.info.tags = input.info.tags.technical_only();
    }
    // Kapak yalnız etiketlerle birlikte istenirse yazılır; WAV'a hiç yazılmaz.
    let cover = to != Format::Wav && input.info.tags.cover.is_some();
    ctl.check()?;
    let mut out = StreamFile::create(dir)?;
    let merged;
    {
        let info = &input.info;
        let mut enc: Box<dyn Encoder + '_> = match to {
            Format::Wav => Box::new(wav::Encoder::new(&mut out, info)?),
            Format::Flac => Box::new(flac::Encoder::new(&mut out, info)?),
            Format::Mp3 => Box::new(mp3::Encoder::new(&mut out, info)?),
            Format::Ogg => Box::new(vorbis::Encoder::new(&mut out, info)?),
            _ => return Err(ConvertError::Unsupported),
        };
        merged = enc.merges_channels();
        let mut reported = 0.05f32;
        let mut last_report = Instant::now();
        while let Some(block) = input.next()? {
            enc.write(block)?;
            ctl.check()?;
            let p = input
                .fraction_done()
                .map_or(reported, |f| (0.05 + 0.9 * f).max(reported));
            // Değişmese de saniyede bir bildirilir: işçiyi izleyen süreç, uzun bir
            // dönüşümü donmuş sanıp durdurmasın.
            if p - reported >= 0.005 || last_report.elapsed() >= Duration::from_secs(1) {
                reported = p;
                last_report = Instant::now();
                (ctl.progress)(p);
            }
        }
        enc.finish()?;
    }
    ctl.check()?;
    let path = out.commit(dir, stem, to)?;
    (ctl.progress)(1.0);
    let notes = [
        ("otherAudio", input.info.tracks > 1),
        ("laterParts", input.more),
        ("surround", merged),
        ("songInfo", song),
        ("coverArt", pictures && !cover),
    ];
    Ok(Output {
        files: vec![path],
        dir: None,
        notes: notes
            .into_iter()
            .filter_map(|(code, lost)| lost.then_some(code))
            .collect(),
    })
}

/// Tam ölçekli 32 bit örneği `bits` bitlik tam sayıya yuvarlar.
fn to_bits(x: i32, bits: u32) -> i32 {
    if bits >= 32 {
        return x;
    }
    let shift = 32 - bits;
    let max = (1i64 << (bits - 1)) - 1;
    let v = (i64::from(x) + (1i64 << (shift - 1))) >> shift;
    v.min(max) as i32
}

fn to_f32(x: i32) -> f32 {
    x as f32 / 2_147_483_648.0
}

/// Çok kanallı sesi iki kanala indirmek için kanal başına (sol, sağ) katsayıları (ITU-R
/// BS.775): ön sol/sağ kendi tarafına tam, yan/arka/üst kanallar kendi tarafına −3 dB,
/// ortadakiler iki yana −3 dB ile gider, LFE atılır. Toplam, kırpılma olmasın diye en büyük
/// tarafın katsayı toplamına bölünür.
fn stereo_downmix(channels: usize, layout: Option<Position>) -> Vec<(f32, f32)> {
    const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2; // −3 dB
    let mut coef: Vec<(f32, f32)> = match layout {
        Some(pos) if pos.bits().count_ones() as usize == channels => pos
            .iter_names()
            .map(|(name, _)| {
                let side = if name.starts_with("FRONT_") {
                    1.0
                } else {
                    HALF
                };
                if name.contains("LFE") {
                    (0.0, 0.0)
                } else if name.contains("LEFT") {
                    (side, 0.0)
                } else if name.contains("RIGHT") {
                    (0.0, side)
                } else {
                    (HALF, HALF)
                }
            })
            .collect(),
        // Konumu bilinmeyen kanallar: sırayla sol ve sağ.
        _ => (0..channels)
            .map(|i| if i % 2 == 0 { (1.0, 0.0) } else { (0.0, 1.0) })
            .collect(),
    };
    let left: f32 = coef.iter().map(|c| c.0).sum();
    let right: f32 = coef.iter().map(|c| c.1).sum();
    let norm = left.max(right).max(1.0);
    for c in &mut coef {
        c.0 /= norm;
        c.1 /= norm;
    }
    coef
}

/// Kaynak kanallarını kodlayıcının istediği kanallara çevirir.
pub(crate) struct Mix {
    in_ch: usize,
    kind: MixKind,
    out: Vec<i32>,
}

enum MixKind {
    Same,
    /// Her çıkış kanalı için kaynak kanal sırası.
    Reorder(Vec<usize>),
    /// Stereoya indirme katsayıları.
    Stereo(Vec<(f32, f32)>),
}

impl Mix {
    fn same(channels: usize) -> Self {
        Mix {
            in_ch: channels,
            kind: MixKind::Same,
            out: Vec::new(),
        }
    }

    fn reorder(channels: usize, order: Vec<usize>) -> Self {
        Mix {
            in_ch: channels,
            kind: MixKind::Reorder(order),
            out: Vec::new(),
        }
    }

    fn stereo(channels: usize, layout: Option<Position>) -> Self {
        Mix {
            in_ch: channels,
            kind: MixKind::Stereo(stereo_downmix(channels, layout)),
            out: Vec::new(),
        }
    }

    fn merges(&self) -> bool {
        matches!(self.kind, MixKind::Stereo(_))
    }

    fn out_channels(&self) -> usize {
        match &self.kind {
            MixKind::Same => self.in_ch,
            MixKind::Reorder(o) => o.len(),
            MixKind::Stereo(_) => 2,
        }
    }

    fn apply<'a>(&'a mut self, input: &'a [i32]) -> &'a [i32] {
        match &self.kind {
            MixKind::Same => input,
            MixKind::Reorder(order) => {
                self.out.clear();
                for frame in input.chunks_exact(self.in_ch) {
                    self.out.extend(order.iter().map(|&i| frame[i]));
                }
                &self.out
            }
            MixKind::Stereo(coef) => {
                self.out.clear();
                for frame in input.chunks_exact(self.in_ch) {
                    let (mut l, mut r) = (0f32, 0f32);
                    for (&s, &(cl, cr)) in frame.iter().zip(coef) {
                        let s = to_f32(s);
                        l += s * cl;
                        r += s * cr;
                    }
                    self.out.push(from_f32(l));
                    self.out.push(from_f32(r));
                }
                &self.out
            }
        }
    }
}

fn from_f32(x: f32) -> i32 {
    // `as` doyurarak çevirir (NaN → 0).
    (f64::from(x) * 2_147_483_648.0) as i32
}

fn layout_of(ch: &Channels) -> Option<Position> {
    match ch {
        Channels::Positioned(p) => Some(*p),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_bits_rounds_and_saturates() {
        assert_eq!(to_bits(0x1234_5678, 32), 0x1234_5678);
        assert_eq!(to_bits(0x1234_0000, 16), 0x1234);
        assert_eq!(to_bits(0x1234_8000, 16), 0x1235);
        assert_eq!(to_bits(i32::MAX, 16), i32::from(i16::MAX));
        assert_eq!(to_bits(i32::MIN, 16), i32::from(i16::MIN));
        assert_eq!(to_bits(i32::MIN, 24), -(1 << 23));
        assert_eq!(to_bits(0x7FFF_FF00, 24), (1 << 23) - 1);
    }

    #[test]
    fn downmix_of_5_1() {
        let layout = Position::FRONT_LEFT
            | Position::FRONT_RIGHT
            | Position::FRONT_CENTER
            | Position::LFE1
            | Position::REAR_LEFT
            | Position::REAR_RIGHT;
        let c = stereo_downmix(6, Some(layout));
        assert_eq!(c.len(), 6);
        // FL yalnızca sola, FR yalnızca sağa, FC ikisine eşit, LFE hiçbirine; arka kanallar
        // önün −3 dB altında.
        assert!(c[0].0 > 0.0 && c[0].1 == 0.0);
        assert!(c[1].0 == 0.0 && c[1].1 > 0.0);
        assert!((c[2].0 - c[2].1).abs() < 1e-6 && c[2].0 > 0.0);
        assert_eq!(c[3], (0.0, 0.0));
        assert!((c[4].0 / c[0].0 - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        assert_eq!(c[4].1, 0.0);
        // Hiçbir taraf 1'i aşmaz.
        assert!(c.iter().map(|x| x.0).sum::<f32>() <= 1.0 + 1e-6);
    }

    #[test]
    fn downmix_without_positions_alternates() {
        let c = stereo_downmix(4, None);
        assert_eq!(c, [(0.5, 0.0), (0.0, 0.5), (0.5, 0.0), (0.0, 0.5)]);
    }
}
