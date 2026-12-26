//! Altyazı: SRT, WebVTT, ASS/SSA ve süreleri yazılı düz metin; birbirlerine ve düz metne çevrilir.
//!
//! Kaynak altyazı altyazı okunur ([`Cue`]), hedefin kurallarıyla yazılır. Taşınanlar süre, yazı, satır
//! sonları, kalın/eğik/altı çizili, yazının kendi rengi ve ekranın üstünde mi altında mı durduğu. Yazı
//! tipi, boyut, kesin yer ve hareket (ASS) öteki biçimlerde yoktur; varsa söylenir. Çıktı UTF-8'dir.

mod ass;
mod encoding;
mod plain;
mod srt;
#[cfg(test)]
mod tests;
mod vtt;

use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use pf_core::Format;

use crate::{finish_single, Control, ConvertError, Output};

/// Üç saatlik filmin altyazısı 200 KB'tır; en süslü ASS birkaç MB.
const MAX_INPUT: u64 = 64 << 20;

/// Yazının görünüşü. Renk yalnız yazının içinde söylenmişse taşınır.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Look {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    color: Option<[u8; 3]>,
}

#[derive(Debug, Clone, PartialEq)]
struct Run {
    text: String,
    look: Look,
}

/// Ekranda birlikte duran yazı.
#[derive(Debug, Clone, PartialEq)]
struct Cue {
    /// Milisaniye.
    start: u64,
    end: u64,
    /// Ekrandaki yeri, sayı tuşlarındaki gibi: 2 alt orta, 8 üst orta.
    place: u8,
    lines: Vec<Vec<Run>>,
}

const BOTTOM: u8 = 2;
/// Bitişi bilinmeyen yazı sonraki başlayana dek durur, en çok bu kadar (milisaniye).
const HOLD: u64 = 5_000;

#[derive(Debug, Default)]
struct Track {
    cues: Vec<Cue>,
    /// Kaynakta başka biçimlerin taşıyamadığı bir görünüş (yazı tipi, yer, hareket, çizim) vardı.
    styled: bool,
    /// Süresi olmayan yazı dışarıda kaldı.
    untimed: bool,
}

/// Yazıyı biçimiyle biriktirir.
#[derive(Default)]
struct Pen {
    lines: Vec<Vec<Run>>,
    look: Look,
}

impl Pen {
    fn write(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.lines.is_empty() {
            self.lines.push(vec![]);
        }
        let line = self.lines.last_mut().expect("en az bir satır");
        match line.last_mut() {
            Some(r) if r.look == self.look => r.text += text,
            _ => line.push(Run {
                text: text.to_owned(),
                look: self.look,
            }),
        }
    }

    fn newline(&mut self) {
        self.lines.push(vec![]);
    }

    /// Boş satırlar (SRT ve VTT'de altyazıyı bitirirler) ve satır başı ile sonundaki boşluklar atılır.
    fn finish(self) -> Vec<Vec<Run>> {
        let tidy = |mut line: Vec<Run>| {
            let blank = |r: &Run| r.text.trim().is_empty();
            let end = line.iter().rposition(|r| !blank(r)).map_or(0, |i| i + 1);
            line.truncate(end);
            let start = line.iter().position(|r| !blank(r)).unwrap_or(0);
            line.drain(..start);
            if let Some(r) = line.first_mut() {
                r.text = r.text.trim_start().to_owned();
            }
            if let Some(r) = line.last_mut() {
                r.text = r.text.trim_end().to_owned();
            }
            line
        };
        let lines = self.lines.into_iter().map(tidy);
        lines.filter(|l| !l.is_empty()).collect()
    }
}

/// Satırın biçimsiz hâli.
fn bare(line: &[Run]) -> String {
    line.iter().map(|r| r.text.as_str()).collect()
}

/// Zaman sırasına dizer; aynı yazının üst üste duran katmanlarını (ışıltı, gölge) ve kare kare hareket eden
/// tabelanın parçalarını birleştirir. Peş peşe iki kez söylenen söz ayrı kalır.
fn join_repeats(mut cues: Vec<Cue>) -> Vec<Cue> {
    /// Bundan kısa aralık (bir iki kare) görünmez.
    const GAP: u64 = 50;
    /// Bir söz bundan kısa sürmez.
    const PIECE: u64 = 500;
    cues.sort_by_key(|c| c.start);
    let mut out: Vec<Cue> = vec![];
    // Aynı görünen yazının `out`taki son yeri ve son parçasının süresi.
    let mut last = std::collections::HashMap::new();
    for c in cues {
        let length = c.end - c.start;
        let seen = last.entry((c.place, format!("{:?}", c.lines)));
        let (at, piece) = seen.or_insert((usize::MAX, 0));
        match out.get_mut(*at) {
            Some(before)
                if c.start < before.end
                    || c.start <= before.end + GAP && length.min(*piece) < PIECE =>
            {
                before.end = before.end.max(c.end);
            }
            _ => {
                *at = out.len();
                out.push(c);
            }
        }
        *piece = length;
    }
    out
}

/// Satır sonları bir örnek (Windows'ta `\r\n`, eski Mac'te `\r`); uç uca eklenmiş dosyaların arasında kalan
/// işaretler (BOM, Ctrl-Z) atılmış.
fn tidy(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.replace(['\u{feff}', '\u{1a}'], "")
}

/// Metni `from` biçiminden `to` biçimine çevirir; eksik kalanların kodlarıyla.
fn translate(
    text: &str,
    from: Format,
    to: Format,
) -> Result<(String, Vec<&'static str>), ConvertError> {
    let text = &tidy(text);
    let mut track = match from {
        Format::Srt => srt::read(text),
        Format::Vtt => vtt::read(text),
        Format::Ass => ass::read(text),
        Format::Txt => plain::read(text)?,
        _ => return Err(ConvertError::Unsupported),
    };
    track.cues.retain(|c| !c.lines.is_empty());
    track.cues.sort_by_key(|c| c.start);
    if track.cues.is_empty() {
        return Err(ConvertError::NoSubtitles);
    }
    // Sondan başa: sonra başlayan ilk altyazının zamanı ve şu anki.
    let (mut later, mut now) = (u64::MAX, u64::MAX);
    for c in track.cues.iter_mut().rev() {
        if c.start < now {
            (later, now) = (now, c.start);
        }
        if c.end <= c.start {
            c.end = later.min(c.start + HOLD);
        }
    }
    let (out, whole) = match to {
        Format::Srt => (srt::write(&track.cues), true),
        Format::Vtt => vtt::write(&track.cues),
        Format::Ass => (ass::write(&track.cues), true),
        // Düz metinde görünüş beklenmez.
        Format::Txt => {
            track.styled = false;
            (plain::write(&track.cues), true)
        }
        _ => return Err(ConvertError::Unsupported),
    };
    let notes = [
        ("styling", track.styled || !whole),
        ("untimedText", track.untimed),
    ];
    let lost = notes.into_iter().filter(|(_, lost)| *lost);
    Ok((out, lost.map(|(code, _)| code).collect()))
}

/// Dosyanın en çok ilk `limit` baytı.
fn head(src: &Path, limit: u64) -> Result<Vec<u8>, ConvertError> {
    let mut bytes = vec![];
    File::open(src)
        .and_then(|f| f.take(limit).read_to_end(&mut bytes))
        .map_err(|e| ConvertError::from_read(&e))?;
    Ok(bytes)
}

/// Dosya kartı için yeten baş kısım; bir harfin ortasında kesildiyse o harf atılır.
fn sample(src: &Path) -> Vec<u8> {
    const ENOUGH: usize = 1 << 20;
    let mut bytes = head(src, ENOUGH as u64).unwrap_or_default();
    let cut = std::str::from_utf8(&bytes).err();
    if let Some(e) = cut.filter(|e| e.error_len().is_none() && bytes.len() == ENOUGH) {
        bytes.truncate(e.valid_up_to());
    }
    bytes
}

/// Dosyanın harfleri eski ya da bozuk bir kodlamada mı: aynı biçimde yeniden yazmak onu düzeltir.
pub fn needs_utf8(src: &Path) -> bool {
    encoding::decode(&sample(src)).1
}

/// Düz metinde altyazı yapılacak kadar süre var mı.
pub fn has_times(src: &Path) -> bool {
    !pf_core::timing::stamped(&tidy(&encoding::decode(&sample(src)).0)).is_empty()
}

pub(crate) fn convert(
    src: &Path,
    from: Format,
    to: Format,
    ctl: &Control<'_>,
    dir: &Path,
    stem: &OsStr,
) -> Result<Output, ConvertError> {
    let bytes = head(src, MAX_INPUT + 1)?;
    if bytes.len() as u64 > MAX_INPUT {
        return Err(ConvertError::TooLarge);
    }
    let (text, _) = encoding::decode(&bytes);
    ctl.check()?;
    (ctl.progress)(0.3);
    let damaged = text.contains('\u{fffd}');
    let (text, mut notes) = if from == to {
        (text, vec![])
    } else {
        translate(&text, from, to)?
    };
    if damaged {
        notes.push("damaged");
    }
    // Windows'un programları ve televizyonlar UTF-8'i baştaki işaretten tanır; web'de gerekmez.
    let mark = if to == Format::Vtt { "" } else { "\u{feff}" };
    let out = finish_single(dir, stem, to, (mark.to_owned() + &text).as_bytes(), ctl)?;
    Ok(Output { notes, ..out })
}
