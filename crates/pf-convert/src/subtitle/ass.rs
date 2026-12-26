//! ASS (Advanced SubStation Alpha) ve atası SSA.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::hash::{DefaultHasher, Hash, Hasher};

use pf_core::timing::alone;

use super::srt::body;
use super::{join_repeats, Cue, Look, Pen, Track, BOTTOM};

/// `{…}` içindeki etiketleri uygular.
#[derive(Default)]
pub(super) struct Tags {
    /// Yazının biçeminden gelen görünüş; `\r` buna döner.
    base: Look,
    /// Satırın ilk yer etiketi geçerlidir.
    pub place: Option<u8>,
    /// `\p1`: yazı değil çizim komutları.
    drawing: bool,
    /// Taşınamayan bir etiket görüldü.
    pub styled: bool,
}

impl Tags {
    pub fn apply(&mut self, block: &str, look: &mut Look) {
        let mut rest = block;
        while let Some(i) = rest.find('\\') {
            rest = &rest[i + 1..];
            // `\t(0,500,\frz30)`: ayraç içindekiler dıştaki etiketindir.
            let mut depth = 0;
            let ends = |c: char| {
                depth += i32::from(c == '(') - i32::from(c == ')');
                c == '\\' && depth < 1
            };
            let end = rest.find(ends).unwrap_or(rest.len());
            self.tag(rest[..end].trim(), look);
            rest = &rest[end..];
        }
    }

    fn tag(&mut self, tag: &str, look: &mut Look) {
        let digit = usize::from(tag.starts_with(|c: char| c.is_ascii_digit()));
        let letters = tag[digit..].bytes().take_while(u8::is_ascii_alphabetic);
        let (name, value) = tag.split_at(digit + letters.count());
        let on = |base: bool| match value.parse::<i32>() {
            Ok(n) => n == 1 || n == -1 || n > 500,
            Err(_) => base,
        };
        match name {
            "" => {}
            "b" => look.bold = on(self.base.bold),
            "i" => look.italic = on(self.base.italic),
            "u" => look.underline = on(self.base.underline),
            "s" => look.strike = on(self.base.strike),
            "c" | "1c" => look.color = color(value),
            "an" => {
                self.place = self
                    .place
                    .or(value.parse().ok().filter(|n| (1..=9).contains(n)))
            }
            "a" => self.place = self.place.or(value.parse().ok().and_then(old_place)),
            "p" => {
                self.drawing = value.parse().is_ok_and(|n: u32| n > 0);
                self.styled |= self.drawing;
            }
            // Satır bölme kuralı görünüş değildir.
            "q" => {}
            // `\r` ya da `\rBiçem`.
            _ if name.starts_with('r') => {
                *look = self.base;
                self.styled |= tag.len() > 1;
            }
            _ => self.styled = true,
        }
    }
}

/// `&HBBGGRR&`.
fn color(value: &str) -> Option<[u8; 3]> {
    let hex = value.trim_matches('&').trim_start_matches(['H', 'h']);
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some([v as u8, (v >> 8) as u8, (v >> 16) as u8])
}

/// SSA'nın yeri: 1–3 altta, 5–7 üstte, 9–11 ortada.
fn old_place(n: u8) -> Option<u8> {
    let side = n & 3;
    let row = match n >> 2 {
        0 => 0,
        1 => 6,
        2 => 3,
        _ => return None,
    };
    (side > 0).then_some(side + row)
}

#[derive(Default)]
struct Style {
    look: Look,
    place: u8,
    /// Taşınmayan sütunlarının (yazı tipi, boyut, renkler, kenar) özeti: biçemler bunlarla ayrılır.
    rest: u64,
}

/// Sütun adları ve satırın bu adlardaki değerleri. Son sütun virgül içerebilir.
struct Table(Vec<String>);

impl Table {
    fn read(line: &str) -> Self {
        // ASS'nin en geniş tablosu 23 sütundur.
        let names = line.split(',').take(64);
        Table(names.map(|c| c.trim().to_lowercase()).collect())
    }

    fn row<'a>(&'a self, line: &'a str) -> Vec<(&'a str, &'a str)> {
        let cells = line.splitn(self.0.len(), ',');
        self.0.iter().map(String::as_str).zip(cells).collect()
    }
}

fn cell<'a>(row: &[(&str, &'a str)], name: &str) -> Option<&'a str> {
    row.iter().find(|c| c.0 == name).map(|c| c.1)
}

pub(super) fn read(text: &str) -> Track {
    let mut section = String::new();
    let mut styles: HashMap<&str, Style> = HashMap::new();
    let mut columns = Table::read(
        "Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding",
    );
    let mut fields =
        Table::read("Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text");
    // Satırları belge kendi böler: `\n` de satır sonudur.
    let mut own_breaks = false;
    let mut track = Track::default();
    let mut used = HashSet::new();
    let plain = Style {
        place: BOTTOM,
        ..Style::default()
    };
    for line in text.lines() {
        let name = line.trim();
        if name.starts_with('[') && name.ends_with(']') {
            section = name.to_lowercase();
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim_start();
        match (section.as_str(), key.trim().to_lowercase().as_str()) {
            ("[script info]", "wrapstyle") => own_breaks = value.trim() == "2",
            ("[v4 styles]" | "[v4+ styles]", "format") => columns = Table::read(value),
            ("[v4 styles]" | "[v4+ styles]", "style") => {
                let row = columns.row(value);
                let on = |k: &str| cell(&row, k).is_some_and(|v| !matches!(v.trim(), "" | "0"));
                let place = cell(&row, "alignment").and_then(|v| v.trim().parse().ok());
                let place = match section.as_str() {
                    "[v4 styles]" => place.and_then(old_place),
                    _ => place.filter(|n| (1..=9).contains(n)),
                };
                let kept = [
                    "name",
                    "bold",
                    "italic",
                    "underline",
                    "strikeout",
                    "alignment",
                    "marginl",
                    "marginr",
                    "marginv",
                    "encoding",
                ];
                let mut rest = DefaultHasher::new();
                let others = row.iter().filter(|c| !kept.contains(&c.0));
                others.for_each(|c| c.hash(&mut rest));
                let style = Style {
                    look: Look {
                        bold: on("bold"),
                        italic: on("italic"),
                        underline: on("underline"),
                        strike: on("strikeout"),
                        color: None,
                    },
                    place: place.unwrap_or(BOTTOM),
                    rest: rest.finish(),
                };
                styles.insert(value.split(',').next().unwrap_or("").trim(), style);
            }
            ("[events]", "format") => fields = Table::read(value),
            ("[events]", "dialogue") => {
                let row = fields.row(value);
                let time = |k: &str| alone(cell(&row, k)?);
                let (Some(start), Some(end), Some(said)) =
                    (time("start"), time("end"), cell(&row, "text"))
                else {
                    track.untimed = true;
                    continue;
                };
                // Süresi olmayan satır (karaoke kalıbı) hiç görünmez.
                if end <= start {
                    continue;
                }
                let name = cell(&row, "style").map_or("", |s| s.trim().trim_start_matches('*'));
                let style = styles.get(name).or(styles.get("Default")).unwrap_or(&plain);
                let (lines, tags) = words(said, style, own_breaks);
                if lines.is_empty() && !tags.styled {
                    continue;
                }
                used.insert(style.rest);
                track.styled |= tags.styled;
                track.cues.push(Cue {
                    start,
                    end,
                    place: tags.place.unwrap_or(style.place),
                    lines,
                });
            }
            _ => {}
        }
    }
    // Konuşanı renginden, tabelayı yazı tipinden ayıran belge.
    track.styled |= used.len() > 1;
    track.cues.retain(|c| !c.lines.is_empty());
    track.cues = join_repeats(track.cues);
    track
}

/// Bir satırın yazısı.
fn words(said: &str, style: &Style, own_breaks: bool) -> (Vec<Vec<super::Run>>, Tags) {
    let mut pen = Pen {
        look: style.look,
        ..Pen::default()
    };
    let mut tags = Tags {
        base: style.look,
        ..Tags::default()
    };
    let last = said.rfind('}').unwrap_or(0);
    let mut rest = said;
    while let Some(i) = rest.find(['{', '\\']) {
        let write = |pen: &mut Pen, tags: &Tags, t: &str| {
            if !tags.drawing {
                pen.write(t);
            }
        };
        write(&mut pen, &tags, &rest[..i]);
        rest = &rest[i..];
        let closed = said.len() - rest.len() < last;
        let block = rest.strip_prefix('{').filter(|_| closed);
        let block = block.and_then(|r| r.find('}'));
        if let Some(end) = block {
            tags.apply(&rest[1..=end], &mut pen.look);
            rest = &rest[end + 2..];
            continue;
        }
        let mut chars = rest.chars();
        let first = chars.next().unwrap_or('\\');
        let next = chars.next().filter(|_| first == '\\');
        let (shown, used) = match next {
            Some('N') => ("\n", 2),
            Some('n') if own_breaks => ("\n", 2),
            Some('n' | 'h') => (" ", 2),
            Some('{') => ("{", 2),
            Some('}') => ("}", 2),
            // `C:\Notlar`: yazarken araya konan görünmez birleştirici.
            Some(JOINER) => ("\\", 1 + JOINER.len_utf8()),
            _ => (&rest[..1], 1),
        };
        match shown {
            "\n" if !tags.drawing => pen.newline(),
            "\n" => {}
            t => write(&mut pen, &tags, t),
        }
        rest = &rest[used..];
    }
    if !tags.drawing {
        pen.write(rest);
    }
    (pen.finish(), tags)
}

/// Ters bölüyü ardındaki harften ayırır; `\N` satır sonu olmasın.
const JOINER: char = '\u{2060}';

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => out += "\\{",
            '}' => out += "\\}",
            '\\' => {
                out.push('\\');
                // Yazının sonundaysa ardından etiket gelebilir.
                if chars.peek().is_none_or(|c| "Nnh{}".contains(*c)) {
                    out.push(JOINER);
                }
            }
            c => out.push(c),
        }
    }
    out
}

const HEAD: &str = "[Script Info]\r
ScriptType: v4.00+\r
WrapStyle: 0\r
ScaledBorderAndShadow: yes\r
PlayResX: 1280\r
PlayResY: 720\r
\r
[V4+ Styles]\r
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\r
Style: Default,Arial,48,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2.5,1,2,60,60,40,1\r
\r
[Events]\r
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\r
";

pub(super) fn write(cues: &[Cue]) -> String {
    // Saniyenin yüzde biri.
    let time = |ms: u64| {
        let cs = (ms + 5) / 10;
        let s = cs / 100;
        format!(
            "{}:{:02}:{:02}.{:02}",
            s / 3600,
            s / 60 % 60,
            s % 60,
            cs % 100
        )
    };
    let tags = |l: &Look| {
        let color = l
            .color
            .map(|[r, g, b]| format!("\\c&H{b:02X}{g:02X}{r:02X}&"));
        let on = [
            (l.bold, "\\b1", "\\b0"),
            (l.italic, "\\i1", "\\i0"),
            (l.underline, "\\u1", "\\u0"),
            (l.strike, "\\s1", "\\s0"),
            (color.is_some(), color.as_deref().unwrap_or(""), "\\c"),
        ];
        let on = on.iter().filter(|t| t.0);
        let block = |t: String| if t.is_empty() { t } else { format!("{{{t}}}") };
        (
            block(on.clone().map(|t| t.1).collect()),
            block(on.map(|t| t.2).collect()),
        )
    };
    let mut out = HEAD.to_owned();
    for c in cues {
        let _ = write!(
            out,
            "Dialogue: 0,{},{},Default,,0,0,0,,",
            time(c.start),
            time(c.end.max(c.start + 10))
        );
        if c.place != BOTTOM {
            let _ = write!(out, "{{\\an{}}}", c.place);
        }
        out += &body(c, "\\N", escaped, tags);
        out += "\r\n";
    }
    out
}
