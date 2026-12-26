//! SRT (SubRip).

use std::fmt::Write;

use pf_core::timing::mended;

use super::ass::Tags;
use super::{vtt, Cue, Look, Pen, Track, BOTTOM};

/// Yalnız zaman satırlarına güvenilir: numarası, boş satırı eksik ya da yazısında boş satır olan dosyalar
/// da okunur.
pub(super) fn read(text: &str) -> Track {
    let lines: Vec<&str> = text.lines().collect();
    let mut last = (0, 0);
    let times: Vec<_> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let time = mended(l, last)?;
            last = (time.0, time.1);
            Some((i, time))
        })
        .collect();
    let number = |l: &str| l.trim().parse::<u32>().ok();
    let blank = |l: &&&str| l.trim().is_empty();
    // `at`teki zaman satırının üstündeki numara; araya boş satır girmiş olabilir.
    let above = |at: usize| number(lines[..at].iter().rfind(|l| !blank(l))?);
    // Numarasız dosyada tek başına duran sayı yazıdır.
    let direct = |at: usize| {
        let apart = at < 2 || lines[at - 2].trim().is_empty();
        at > 0 && apart && number(lines[at - 1]).is_some()
    };
    let numbered = times.first().is_some_and(|t| above(t.0).is_some())
        || times.iter().filter(|t| direct(t.0)).count() * 2 > times.len();
    let mut track = Track::default();
    if let Some((first, _)) = times.first() {
        let before = lines[..*first].iter().filter(|l| !blank(l)).count();
        track.untimed = before > usize::from(above(*first).is_some());
    }
    for (k, &(at, (start, end, beside))) in times.iter().enumerate() {
        let next = times.get(k + 1).map(|t| t.0);
        let mut body = &lines[at + 1..next.unwrap_or(lines.len())];
        // Sonda sıradaki altyazının numarası durur: ya zaman satırının hemen üstünde ya da sırası tutuyorsa
        // boş satırla ayrılmış.
        let last = body.iter().rposition(|l| !blank(&l));
        if let (Some(_), Some(last), true) = (next, last, numbered) {
            let n = number(body[last]);
            let following = above(at).and_then(|o| o.checked_add(1));
            if n.is_some() && (last + 1 == body.len() || n == following) {
                body = &body[..last];
            }
        }
        let mut pen = Pen::default();
        let mut tags = Tags::default();
        let mut colors = vec![];
        // Zamanın yanında eski dosyalarda koordinat (`X1:…`), VTT'den gelenlerde onun ayarları, bazılarında
        // yazının kendisi durur.
        let settings = beside
            .split_whitespace()
            .next()
            .is_some_and(vtt::is_setting);
        let place = if settings { vtt::place(beside) } else { BOTTOM };
        let beside = Some(beside).filter(|b| !settings && !b.starts_with("X1:"));
        for (i, line) in beside.iter().chain(body).enumerate() {
            if i > 0 {
                pen.newline();
            }
            markup(&mut pen, &mut tags, &mut colors, line);
        }
        track.styled |= tags.styled;
        track.cues.push(Cue {
            start,
            end,
            place: tags.place.unwrap_or(place),
            lines: pen.finish(),
        });
    }
    track
}

type Color = Option<[u8; 3]>;

fn markup(pen: &mut Pen, tags: &mut Tags, colors: &mut Vec<Color>, line: &str) {
    let last = line.rfind('}').unwrap_or(0);
    let mut rest = line;
    while let Some(i) = rest.find(['<', '{', '&']) {
        pen.write(&rest[..i]);
        rest = &rest[i..];
        let used = match rest.as_bytes()[0] {
            b'<' => tag(rest, pen, tags, colors),
            // Oynatıcıların çoğu ASS'nin `{\an8}` gibi etiketlerini SRT'de de anlar.
            b'{' if rest.starts_with("{\\") && line.len() - rest.len() < last => {
                rest.find('}').map(|end| {
                    tags.apply(&rest[1..end], &mut pen.look);
                    end + 1
                })
            }
            b'{' => None,
            _ => entity(rest).map(|(c, n)| {
                pen.write(c.encode_utf8(&mut [0; 4]));
                n
            }),
        };
        // Etiket olmayan işaret yazıdandır.
        let used = used.unwrap_or_else(|| {
            pen.write(&rest[..1]);
            1
        });
        rest = &rest[used..];
    }
    pen.write(rest);
}

/// `<i>` gibi bilinen etiketi uygular; uzunluğu. Bilinmeyen (`<müzik>`) yazıdandır.
fn tag(text: &str, pen: &mut Pen, tags: &mut Tags, colors: &mut Vec<Color>) -> Option<usize> {
    let end = text.bytes().take(300).position(|b| b == b'>')?;
    let inner = text[1..end].trim().to_ascii_lowercase();
    let (on, inner) = match inner.strip_prefix('/') {
        Some(t) => (false, t),
        None => (true, inner.as_str()),
    };
    let name = inner.split(char::is_whitespace).next().unwrap_or("");
    match name {
        "b" | "strong" => pen.look.bold = on,
        "i" | "em" => pen.look.italic = on,
        "u" => pen.look.underline = on,
        "s" | "strike" => pen.look.strike = on,
        "font" if on => {
            colors.push(pen.look.color);
            let value = inner
                .split_once("color=")
                .map(|v| v.1.trim_start_matches(['"', '\'']));
            let value = value.and_then(|v| v.split(['"', '\'', ' ']).next());
            let known = value.and_then(color);
            // Yazı tipi, boyut ya da bilinmeyen renk.
            let other = inner.contains("face=") || inner.contains("size=");
            tags.styled |= other || value.is_some() && known.is_none();
            pen.look.color = known.or(pen.look.color);
        }
        "font" => pen.look.color = colors.pop().flatten(),
        "br" | "br/" => pen.newline(),
        // Web sayfasından gelmiş, burada karşılığı olmayan etiketler.
        "span" | "div" | "p" | "big" | "small" | "center" | "sub" | "sup" | "a" => {}
        _ => return None,
    }
    Some(end + 1)
}

/// WebVTT'nin sınıf olarak da tanıdığı hazır renkler.
pub(super) const NAMED: [(&str, [u8; 3]); 8] = [
    ("white", [255, 255, 255]),
    ("lime", [0, 255, 0]),
    ("cyan", [0, 255, 255]),
    ("red", [255, 0, 0]),
    ("yellow", [255, 255, 0]),
    ("magenta", [255, 0, 255]),
    ("blue", [0, 0, 255]),
    ("black", [0, 0, 0]),
];

/// `#f80`, `#ff8800` ya da HTML'in renk adı.
fn color(value: &str) -> Color {
    const MORE: [(&str, u32); 14] = [
        ("aqua", 0x00_FFFF),
        ("brown", 0xA5_2A2A),
        ("fuchsia", 0xFF_00FF),
        ("gold", 0xFF_D700),
        ("gray", 0x80_8080),
        ("green", 0x00_8000),
        ("grey", 0x80_8080),
        ("maroon", 0x80_0000),
        ("navy", 0x00_0080),
        ("olive", 0x80_8000),
        ("orange", 0xFF_A500),
        ("pink", 0xFF_C0CB),
        ("purple", 0x80_0080),
        ("silver", 0xC0_C0C0),
    ];
    if let Some((_, c)) = NAMED.iter().find(|(n, _)| *n == value) {
        return Some(*c);
    }
    let hex = value.trim_start_matches('#');
    let short = hex.len() == 3;
    let named = MORE.iter().find(|(n, _)| *n == value).map(|c| c.1);
    let v = named.or_else(|| {
        let v = u32::from_str_radix(hex, 16).ok();
        v.filter(|_| short || hex.len() == 6)
    })?;
    if short {
        return Some([
            (v >> 8) as u8 * 17,
            (v >> 4 & 15) as u8 * 17,
            (v & 15) as u8 * 17,
        ]);
    }
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// `&amp;`, `&#39;`: karakteri ve uzunluğu.
pub(super) fn entity(text: &str) -> Option<(char, usize)> {
    let end = text.bytes().take(10).position(|b| b == b';')?;
    let name = text.get(1..end)?;
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "hellip" => '…',
        "ndash" => '–',
        "mdash" => '—',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "lrm" => '\u{200e}',
        "rlm" => '\u{200f}',
        _ => {
            let n = name.strip_prefix('#')?;
            let code = match n.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => n.parse(),
            };
            char::from_u32(code.ok()?).filter(|c| !c.is_control())?
        }
    };
    Some((c, end + 1))
}

pub(super) fn time(ms: u64, mark: char) -> String {
    let (s, h) = (ms / 1000, ms / 3_600_000);
    format!(
        "{h:02}:{:02}:{:02}{mark}{:03}",
        s / 60 % 60,
        s % 60,
        ms % 1000
    )
}

/// Satırları etiketleriyle yazar. `tags`: bir görünüşün açan ve kapatan etiketleri.
pub(super) fn body(
    cue: &Cue,
    newline: &str,
    text: impl Fn(&str) -> String,
    tags: impl Fn(&Look) -> (String, String),
) -> String {
    let mut out = String::new();
    let mut look = Look::default();
    for (i, line) in cue.lines.iter().enumerate() {
        if i > 0 {
            // Biçim değişiyorsa etiket biten satırda kapanır.
            if line.first().is_some_and(|r| r.look != look) {
                out += &tags(&look).1;
                look = Look::default();
            }
            out += newline;
        }
        for r in line {
            if r.look != look {
                out += &tags(&look).1;
                out += &tags(&r.look).0;
                look = r.look;
            }
            out += &text(&r.text);
        }
    }
    out + &tags(&look).1
}

pub(super) fn write(cues: &[Cue]) -> String {
    let tags = |l: &Look| {
        let color = l
            .color
            .map(|[r, g, b]| format!("<font color=\"#{r:02x}{g:02x}{b:02x}\">"));
        let on = [
            (l.bold, "<b>", "</b>"),
            (l.italic, "<i>", "</i>"),
            (l.underline, "<u>", "</u>"),
            (l.strike, "<s>", "</s>"),
            (color.is_some(), color.as_deref().unwrap_or(""), "</font>"),
        ];
        let on = on.iter().filter(|t| t.0);
        (
            on.clone().map(|t| t.1).collect(),
            on.rev().map(|t| t.2).collect(),
        )
    };
    let mut out = String::new();
    for (i, c) in cues.iter().enumerate() {
        let _ = write!(
            out,
            "{}\r\n{} --> {}\r\n",
            i + 1,
            time(c.start, ','),
            time(c.end, ',')
        );
        if c.place != BOTTOM {
            let _ = write!(out, "{{\\an{}}}", c.place);
        }
        out += &body(c, "\r\n", str::to_owned, tags);
        out += "\r\n\r\n";
    }
    out
}
