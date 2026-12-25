//! Hücre yazısının ölçülmesi: yazı tipi karşılıkları, satır kırma ve sığdırma. Ölçüler ölçeksiz
//! puntodur; satır sonları burada belirlenir, dizgi motoruna bırakılmaz.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::grid::DOT;
use super::numfmt;
use super::styles::FontStyle;
use crate::typeset::{map_font, Fonts};
use crate::{faces, Cells, Locale};

/// Bir hücreden sayfaya konacak en uzun yazı; ötesi hiçbir hücreye sığmaz.
const MAX_CHARS: usize = 8000;

/// Bir yazı tipinin elimizdeki karşılığı ve asıl ölçüleri (em).
#[derive(Debug, Clone)]
pub(super) struct Face {
    pub family: String,
    /// Asıl yazı tipiyle aynı genişlikte.
    pub exact: bool,
    pub digit: f64,
    /// Windows'un satır ölçüleri: çok satırlı yazı ve satır yüksekliği bunlarla sayılır. `lead`
    /// satır arası boşluktur, `ascent`in içindedir.
    pub ascent: f64,
    pub descent: f64,
    pub lead: f64,
    /// Tek satırın hücredeki kutusu: Carlito'nunki satır aralığını saymaz.
    pub over: f64,
    pub under: f64,
    /// Doğu Asya yazı tipi.
    pub east: bool,
    /// MS Gothic ve MS Mincho ailesi: satırına Excel'in koyduğu pay ötekilerinkinden büyüktür.
    japan: bool,
    /// Kâğıttaki satırın üstüne eklenen pay, em.
    extra: f64,
}

/// Elimizde olmayan yazı tipleri: genişliği en yakın karşılık ve asıl rakam genişliği. Sütunlar
/// asıl yazı tipinin rakamıyla ölçülür (ECMA-376 18.3.1.13).
const STAND_INS: &[(&str, &str, f64)] = &[
    ("tahoma", "Liberation Sans", 0.5459),
    ("verdana", "DejaVu Sans", 0.6357),
    ("segoe ui", "Liberation Sans", 0.5391),
    ("ms sans serif", "Liberation Sans", 0.5562),
    ("microsoft sans serif", "Liberation Sans", 0.5562),
    ("helv", "Liberation Sans", 0.5562),
    ("arial unicode ms", "Liberation Sans", 0.5562),
    ("arial cyr", "Liberation Sans", 0.5562),
    ("arial mt", "Liberation Sans", 0.5562),
    ("geneva", "Liberation Sans", 0.5562),
    ("trebuchet ms", "Liberation Sans", 0.5244),
    ("century gothic", "Liberation Sans", 0.5537),
    ("open sans", "Liberation Sans", 0.5718),
    ("lucida sans", "Liberation Sans", 0.6323),
    ("lucida sans unicode", "Liberation Sans", 0.6323),
    ("lucida sans typewriter", "Liberation Mono", 0.6025),
    ("lucida console", "Liberation Mono", 0.6025),
    ("consolas", "Liberation Mono", 0.5498),
    ("georgia", "Liberation Serif", 0.6138),
    ("palatino linotype", "Liberation Serif", 0.5),
    ("book antiqua", "Liberation Serif", 0.5),
];

/// Doğu Asya yazı tiplerinin rakamı; karşılıklarınınki başka genişliktedir. Sayılar bu yazı
/// tipleriyle kaydedilmiş dosyaların sütunlarından (96, 120 ve 144 dpi).
const OWN_DIGITS: &[(&str, f64)] = &[
    ("yu gothic", 0.5542),
    ("游ゴシック", 0.5542),
    ("ｍｓ", 0.5),
    ("ms pgothic", 0.5),
    ("ms gothic", 0.5),
    ("ms mincho", 0.5),
    ("ms pmincho", 0.5),
    ("simsun", 0.5),
    ("宋体", 0.5),
];

/// Japon Excel'inin eski varsayılan yazı tipleri; dosyalarda çoğu kez Japonca adlarıyla geçer.
const MS_JAPANESE: [&str; 9] = [
    "ms gothic",
    "ms pgothic",
    "ms ui gothic",
    "ms mincho",
    "ms pmincho",
    "ｍｓ ゴシック",
    "ｍｓ ｐゴシック",
    "ｍｓ 明朝",
    "ｍｓ ｐ明朝",
];

/// Ölçme ortamı.
pub(super) struct Env<'a> {
    pub fonts: &'a Fonts,
    pub locale: Locale,
    /// Harfler yazıcının noktalarına oturur; Excel satırları böyle böler.
    dots: bool,
    faces: RefCell<HashMap<String, Rc<Face>>>,
}

impl<'a> Env<'a> {
    pub fn new(fonts: &'a Fonts, locale: Locale, cells: Cells) -> Self {
        Env {
            fonts,
            locale,
            dots: cells == Cells::Excel,
            faces: RefCell::default(),
        }
    }

    pub fn face(&self, name: &str) -> Rc<Face> {
        if let Some(f) = self.faces.borrow().get(name) {
            return f.clone();
        }
        let lower = name.trim().to_lowercase();
        let known = (!self.fonts.has(name))
            .then(|| STAND_INS.iter().find(|k| k.0 == lower))
            .flatten();
        let (family, exact) = match known {
            Some(k) => (k.1.to_owned(), false),
            None => map_font(name, self.fonts),
        };
        let own = self.fonts.width(&family, false, "0123456789") / 10.0;
        // Yerine benzeri konan yazı tipinin satırı yine kendi yüksekliğindedir; aynı genişlikteki
        // karşılıkların satırı da aynıdır.
        let digit = OWN_DIGITS.iter().find(|k| lower.starts_with(k.0));
        let digit = digit.filter(|_| !self.fonts.has(name)).map(|k| k.1);
        let own_box = faces::own_box(&lower);
        let real = own_box.filter(|b| !exact && !b.east);
        let japan = self.dots && MS_JAPANESE.contains(&&*lower);
        let (ascent, descent, lead) = match real {
            _ if japan => (0.8594, 0.1406, 0.0),
            Some(b) => (b.ascent + b.lead, b.descent, b.lead),
            None => {
                let m = self.fonts.line_metrics(&family);
                (m.ascent, m.descent, self.fonts.leading(&family))
            }
        };
        let (over, under) = if family == "Carlito" && !self.dots {
            (0.75, 0.25)
        } else {
            (ascent - if self.dots { lead } else { 0.0 }, descent)
        };
        let f = Rc::new(Face {
            family,
            exact,
            digit: match known.map(|k| k.2).or(digit) {
                Some(k) => k,
                None if own > 0.0 => own,
                None => 0.507,
            },
            ascent,
            descent,
            lead,
            over,
            under,
            japan,
            // Aptos'un ekrandaki satırı Calibri'ninki kadardır, kâğıttaki daha yüksek: 11 puntoda
            // 127 nokta (üç gerçek Excel PDF'inde).
            extra: if lower.starts_with("aptos") {
                0.0761
            } else {
                0.0
            },
            east: own_box.is_some_and(|b| b.east) || lower.chars().any(|c| c > '\u{2E80}'),
        });
        self.faces.borrow_mut().insert(name.to_owned(), f.clone());
        f
    }

    pub fn width(&self, f: &FontStyle, text: &str) -> f64 {
        self.advance(&self.face(&f.name).family, f.bold, drawn_size(f), text)
    }

    fn advance(&self, family: &str, bold: bool, size: f64, text: &str) -> f64 {
        if !self.dots {
            return self.fonts.width(family, bold, text) * size;
        }
        let tall = (size / DOT).round();
        let each = |em: f64| (em * tall).round();
        self.fonts.width_by(family, bold, text, each) * DOT
    }

    /// Excel'in bu yazı tipine verdiği satır yüksekliği: 96 dpi ekranda yazının pikselleri ve iki
    /// piksel boşluk (Calibri 11 → 15, Arial 10 → 12,75, Calibri 14 → 18,75).
    pub fn line(&self, f: &FontStyle) -> f64 {
        self.line_at(f, 96.0).clamp(6.0, 409.5)
    }

    /// Aynı yükseklik başka çözünürlükteki ekranda (Calibri 11: 120 dpi'da 14,4, 144'te 14,5).
    pub fn line_at(&self, f: &FontStyle, dpi: f64) -> f64 {
        let face = self.face(&f.name);
        let px = (f.size * dpi / 72.0).round();
        if face.japan {
            // 9 punto → 11,25; 11 → 13,5; 14 → 17,25; 16 → 18,75.
            return (px + 2.0 + (px / 9.0).floor().max(1.0)) * 72.0 / dpi;
        }
        let low = if px < 11.0 { 0.0 } else { 3.0 };
        let h = (face.ascent * px).round() + (face.descent * px).round().max(low) + 2.0;
        h * 72.0 / dpi
    }

    /// Kâğıttaki satır (punto): yazının 600 dpi'daki ölçüleri ve hücre çizgisinin sekiz noktası.
    pub fn printed_line(&self, f: &FontStyle) -> f64 {
        let (up, down) = self.rise(f, 1.0);
        up + down
    }

    /// Satırın taban çizgisinin üstünde ve altında tuttuğu yer. `zoom`, yazının boyuna katılmış
    /// ölçektir: Excel satırı ölçeksiz boyda kurar, sonra küçültür.
    fn rise(&self, f: &FontStyle, zoom: f64) -> (f64, f64) {
        let face = self.face(&f.name);
        if !self.dots {
            return (face.ascent * f.size, face.descent * f.size);
        }
        let px = (f.size / zoom / DOT).round();
        // Kalın Arial'in Windows'taki satırı incesininkinden yüksektir (8, 10 ve 12 puntoda ölçüldü).
        let (above, below) = if f.bold && face.exact && face.family == "Liberation Sans" {
            (0.934, 0.224)
        } else {
            (face.ascent - face.lead, face.descent)
        };
        // MS Gothic 11 kâğıtta 102 nokta tutar (44,25 puntoluk satır 40,08): iki yana birer nokta.
        let more = f64::from(u8::from(face.japan));
        let extra = (face.lead * px).floor() + (face.extra * px).round();
        let up = (above * px).round() + extra + 8.0 + more;
        (up * DOT * zoom, ((below * px).round() + more) * DOT * zoom)
    }
}

/// Üst ve alt simgenin çizilen boyu küçüktür.
pub(super) fn drawn_size(f: &FontStyle) -> f64 {
    f.size * if f.raise == 0 { 1.0 } else { 0.65 }
}

/// Aynı biçimdeki yazı parçası.
#[derive(Debug, Clone)]
pub(super) struct Run {
    pub text: String,
    pub font: FontStyle,
}

/// Hücredeki bir satır.
#[derive(Debug, Clone, Default)]
pub(super) struct Line {
    /// Koşunun sırası ve yazısı.
    pub parts: Vec<(usize, String)>,
    pub width: f64,
    /// Taban çizgisinin üstünde ve altında tuttuğu yer.
    ascent: f64,
    descent: f64,
    /// Önceki satırın taban çizgisinden uzaklığı.
    step: f64,
    /// Yazının ilk satırının üstü ve son satırının altı.
    pub over: f64,
    pub under: f64,
    /// Paragrafın sonu; iki yana yaslanmaz.
    pub last: bool,
}

/// Satırların taban çizgileri, yazının üstünden; sonuncusu bütün yüksekliktir.
pub(super) fn baselines(lines: &[Line]) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::with_capacity(lines.len() + 1);
    for (i, l) in lines.iter().enumerate() {
        out.push(match i.checked_sub(1) {
            Some(p) => out[p] + l.step,
            None => l.over,
        });
    }
    let end = lines.last().map_or(0.0, |l| l.under);
    out.push(out.last().map_or(0.0, |y| y + end));
    out
}

/// Satırlara böler: boşlukta ve sözcük içindeki tireden sonra; sözcük hiç sığmıyorsa harf arasında.
/// `room` sonsuzsa yalnız satır sonu işaretlerinde bölünür. `zoom`, yazıların boyuna katılmış ölçek.
pub(super) fn wrap(env: &Env, runs: &[Run], room: f64, zoom: f64) -> Vec<Line> {
    if runs.is_empty() {
        return vec![];
    }
    let mut chars: Vec<(char, usize, f64)> = vec![];
    for (i, r) in runs.iter().enumerate() {
        let face = env.face(&r.font.name);
        let size = drawn_size(&r.font);
        for c in r.text.chars().take(MAX_CHARS.saturating_sub(chars.len())) {
            let w = if c == '\n' {
                0.0
            } else {
                env.advance(&face.family, r.font.bold, size, c.encode_utf8(&mut [0; 4]))
            };
            chars.push((c, i, w));
        }
    }
    let mut out: Vec<Line> = vec![];
    let mut from = 0;
    for end in 0..=chars.len() {
        if end < chars.len() && chars[end].0 != '\n' {
            continue;
        }
        let para = &chars[from..end];
        let font = |i: usize| &runs[i.min(runs.len() - 1)].font;
        let mut start = 0;
        let mut width = 0.0;
        // Son bölünebilir yer.
        let mut cut = None;
        let mut i = 0;
        while i < para.len() {
            let (c, _, w) = para[i];
            if i > start {
                let before = (i >= 2).then(|| para[i - 2].0);
                if breaks(before, para[i - 1].0, c) {
                    cut = Some(i);
                }
            }
            // Excel'de satır sonundaki tire de boşluk gibi kenardan taşabilir.
            let hangs = || c == ' ' || c == '-' && env.dots && para[i - 1].0.is_alphanumeric();
            if i > start && width + w > room + 0.05 && !hangs() {
                let at = cut.filter(|k| *k > start).unwrap_or(i);
                out.push(line(env, &para[start..at], &font, zoom, false));
                (start, i, width, cut) = (at, at, 0.0, None);
                continue;
            }
            width += w;
            i += 1;
        }
        let empty = para.is_empty().then(|| chars.get(end).map_or(0, |c| c.1));
        let mut l = line(env, &para[start..], &font, zoom, true);
        if let Some(i) = empty {
            let f = font(i);
            let face = env.face(&f.name);
            (l.ascent, l.descent) = env.rise(f, zoom);
            (l.over, l.under) = (face.over * f.size, face.under * f.size);
        }
        out.push(l);
        from = end + 1;
    }
    for i in 1..out.len() {
        let step = out[i - 1].descent + out[i].ascent;
        out[i].step = if env.dots {
            (step / DOT).round() * DOT
        } else {
            step
        };
    }
    out
}

fn line<'f>(
    env: &Env,
    chars: &[(char, usize, f64)],
    font: &dyn Fn(usize) -> &'f FontStyle,
    zoom: f64,
    last: bool,
) -> Line {
    // Satır sonundaki boşluk görünmez; ortalamayı ve sağa yaslamayı kaydırmasın.
    let n = chars.iter().rposition(|c| c.0 != ' ').map_or(0, |i| i + 1);
    let chars = if last && n == 0 { chars } else { &chars[..n] };
    let mut l = Line {
        last,
        ..Default::default()
    };
    for (c, run, w) in chars {
        match l.parts.last_mut() {
            Some((i, t)) if i == run => t.push(*c),
            _ => {
                let f = font(*run);
                let face = env.face(&f.name);
                let (up, down) = env.rise(f, zoom);
                l.ascent = l.ascent.max(up);
                l.descent = l.descent.max(down);
                l.over = l.over.max(face.over * f.size);
                l.under = l.under.max(face.under * f.size);
                l.parts.push((*run, c.to_string()));
            }
        }
        l.width += w;
    }
    l
}

/// `a` ile `b` arasında satır bölünebilir mi (UAX 14'ün tablolarda görülen kısmı). Eğik çizgi bölmez:
/// tarih, yol ve "ve/veya" bütün kalır.
fn breaks(before: Option<char>, a: char, b: char) -> bool {
    let wide = |c: char| matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFF01..=0xFF60 | 0x20000..=0x3FFFF);
    if matches!(a, ' ' | '\t' | '\u{200b}' | '\u{2002}' | '\u{2003}') {
        return b != ' ';
    }
    // Bunlardan önce bölünmez.
    if b.is_whitespace() && b != '\u{a0}'
        || ")]}!?,.;:%/-”’»…、。，．：；？！）」』】〉》ー々ぁぃぅぇぉっゃゅょァィゥェォッャュョ"
            .contains(b)
    {
        return false;
    }
    if a == '\u{a0}' || b == '\u{a0}' || a == '\u{2060}' || b == '\u{2060}' {
        return false;
    }
    match a {
        // Eksi işareti sayısından ayrılmaz.
        '-' | '\u{2010}' | '\u{2013}' => before.is_some_and(char::is_alphanumeric),
        '\u{2014}' | '|' | '?' | '!' | '}' => true,
        '(' | '[' | '{' | '“' | '‘' | '«' | '「' | '『' | '（' | '【' => false,
        _ => wide(a) || wide(b),
    }
}

/// Sığmayan sayının yerine yazılacak: Genel biçimde önce ondalıklar azalır, sonra bilimsel yazıma
/// geçilir; o da sığmazsa hücre `#` ile dolar.
pub(super) fn fit_number(env: &Env, f: &FontStyle, v: f64, general: bool, room: f64) -> String {
    if general {
        let fits = |t: &String| env.width(f, t) <= room + 0.05;
        if let Some(t) = numfmt::general_choices(v, env.locale).find(fits) {
            return t;
        }
    }
    let n = (room / env.width(f, "#").max(0.1))
        .floor()
        .clamp(1.0, 255.0);
    "#".repeat(n as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::kit::fonts;

    fn font(name: &str, size: f64) -> FontStyle {
        FontStyle {
            name: name.into(),
            size,
            ..Default::default()
        }
    }

    fn lines(env: &Env, t: &str, room: f64) -> Vec<String> {
        let run = Run {
            text: t.into(),
            font: font("Arial", 10.0),
        };
        wrap(env, &[run], room, 1.0)
            .iter()
            .map(|l| l.parts.iter().map(|p| p.1.as_str()).collect())
            .collect()
    }

    /// Excel'in bilinen varsayılan satır yükseklikleri (dosyalardaki `ht` değerleri).
    #[test]
    fn row_heights_follow_the_font() {
        let env = Env::new(fonts(), Locale::En, Cells::LibreOffice);
        for (name, size, want) in [
            ("Calibri", 8.0, 11.25),
            ("Calibri", 9.0, 12.0),
            ("Calibri", 10.0, 12.75),
            ("Calibri", 11.0, 15.0),
            ("Calibri", 12.0, 15.75),
            ("Calibri", 14.0, 18.75),
            ("Calibri", 16.0, 21.0),
            ("Calibri", 18.0, 23.25),
            ("Calibri", 20.0, 26.25),
            ("Arial", 8.0, 11.25),
            ("Arial", 9.0, 12.0),
            ("Arial", 10.0, 12.75),
            ("Arial", 11.0, 14.25),
            ("Arial", 12.0, 15.0),
            ("Times New Roman", 10.0, 12.75),
        ] {
            assert_eq!(env.line(&font(name, size)), want, "{name} {size}");
        }
    }

    /// Elimizde olmayan yazı tipinin satırı, yerine çizileninkiyle değil kendi ölçüsüyle sayılır.
    #[test]
    fn missing_fonts_keep_their_own_line() {
        let env = Env::new(fonts(), Locale::En, Cells::Excel);
        let (black, arial) = (env.face("Arial Black"), env.face("Arial"));
        let own = faces::own_box("Arial Black").unwrap();
        assert_eq!(
            (black.ascent, black.descent),
            (own.ascent + own.lead, own.descent)
        );
        assert!(black.ascent > arial.ascent + 0.1);
        // Word'ün Doğu Asya payı Excel'de yoktur.
        assert!(env.face("SimSun").ascent < faces::line_box("SimSun").unwrap().ascent);
    }

    /// Bir hücredeki satırların arası, gerçek Excel PDF'lerinden (yazıcı noktası): varsayılan satır
    /// kadardır ve ölçekle küçülür.
    #[test]
    fn lines_are_as_far_apart_as_excel_prints_them() {
        let env = Env::new(fonts(), Locale::En, Cells::Excel);
        for (name, size, bold, zoom, want) in [
            ("Calibri", 11.0, false, 1.0, 121.0),
            ("Calibri", 11.0, false, 0.92, 111.0),
            ("Calibri", 11.0, false, 0.6, 73.0),
            ("Calibri", 11.0, false, 0.36, 44.0),
            ("Calibri", 12.0, false, 1.0, 130.0),
            ("Arial", 8.0, false, 1.0, 85.0),
            ("Arial", 8.0, false, 0.95, 81.0),
            ("Arial", 8.0, true, 1.0, 88.0),
            ("Arial", 8.0, true, 0.95, 84.0),
            ("Arial", 10.0, false, 1.0, 103.0),
            ("Arial", 10.0, true, 1.0, 107.0),
            ("Arial", 12.0, true, 0.55, 69.0),
        ] {
            let run = Run {
                text: "bir\niki".into(),
                font: FontStyle {
                    bold,
                    ..font(name, size * zoom)
                },
            };
            let at = baselines(&wrap(&env, &[run], f64::INFINITY, zoom));
            let got = ((at[1] - at[0]) / DOT).round();
            assert_eq!(got, want, "{name} {size} {bold} {zoom}");
        }
    }

    #[test]
    fn lines_break_at_words() {
        let env = Env::new(fonts(), Locale::En, Cells::LibreOffice);
        assert_eq!(lines(&env, "bir iki üç", 30.0), ["bir iki", "üç"]);
        assert_eq!(lines(&env, "a\n\nb", 100.0), ["a", "", "b"]);
        // Tireden sonra bölünür; eksi işaretinden ve eğik çizgiden sonra bölünmez.
        assert_eq!(lines(&env, "yarı-açık", 25.0), ["yarı-", "açık"]);
        assert_eq!(lines(&env, "2010-11", 26.0), ["2010-", "11"]);
        assert_eq!(lines(&env, "x -10", 18.0), ["x", "-10"]);
        assert_eq!(lines(&env, "ve/veya", 22.0), ["ve/v", "eya"]);
        // Excel'de sığmayan yalnız tireyse satırda kalır.
        let excel = Env::new(fonts(), Locale::En, Cells::Excel);
        let room = |e: &Env| e.width(&font("Arial", 10.0), "mmmm") + 0.1;
        assert_eq!(lines(&excel, "mmmm-ii", room(&excel)), ["mmmm-", "ii"]);
        assert_eq!(lines(&env, "mmmm-ii", room(&env)), ["mmmm", "-ii"]);
        assert_eq!(lines(&excel, "-", 0.1), ["-"]);
        // Sığmayan sözcük harf arasında bölünür, en az bir harf kalır.
        assert_eq!(lines(&env, "mmmm", 18.0), ["mm", "mm"]);
        assert_eq!(lines(&env, "mm", 1.0), ["m", "m"]);
        assert_eq!(lines(&env, "", 10.0), [""]);
        assert!(wrap(&env, &[], 10.0, 1.0).is_empty());
    }

    #[test]
    fn numbers_that_do_not_fit() {
        let env = Env::new(fonts(), Locale::En, Cells::LibreOffice);
        let f = font("Arial", 10.0);
        let fit = |v, general, room| fit_number(&env, &f, v, general, room);
        assert_eq!(fit(1234.56789, true, 37.0), "1234.57");
        assert_eq!(fit(123_456_789.0, true, 45.0), "1.23E+08");
        assert_eq!(fit(123_456_789.0, true, 12.0), "##");
        assert_eq!(fit(1234.5, false, 20.0), "###");
    }
}
