//! WebVTT (W3C).

use std::cell::Cell;
use std::fmt::Write;

use pf_core::timing::range;

use super::srt::{body, entity, time, NAMED};
use super::{bare, Cue, Look, Pen, Track, BOTTOM};

pub(super) fn read(text: &str) -> Track {
    let mut track = Track::default();
    let mut rolling = false;
    let mut speaker = String::new();
    // Başlık ilk boş satıra dek sürer.
    let mut lines = text.lines().peekable();
    while lines
        .next_if(|l| !l.is_empty() && range(l).is_none())
        .is_some()
    {}
    let mut fresh = true;
    while let Some(line) = lines.next() {
        let word = line.split(char::is_whitespace).next().unwrap_or("");
        if fresh && matches!(word, "NOTE" | "STYLE" | "REGION") {
            track.styled |= word != "NOTE";
            // Hemen altında zaman varsa bu bir yorum değil, altyazının adıdır.
            while lines
                .next_if(|l| !l.is_empty() && range(l).is_none())
                .is_some()
            {}
        }
        fresh = line.is_empty();
        let Some((start, end, settings)) = range(line) else {
            track.untimed |= line.contains("-->");
            continue;
        };
        let mut pen = Pen::default();
        let mut open = Open {
            colors: vec![],
            speaker: &mut speaker,
        };
        while let Some(l) = lines.next_if(|l| !l.is_empty() && range(l).is_none()) {
            rolling |= markup(&mut pen, &mut open, l);
            pen.newline();
        }
        track.styled |= settings.contains("vertical:");
        track.cues.push(Cue {
            start,
            end,
            place: place(settings),
            lines: pen.finish(),
        });
    }
    if rolling {
        track.cues = unrolled(track.cues);
    }
    track
}

/// Bir altyazının açık etiketleri.
struct Open<'a> {
    colors: Vec<Option<[u8; 3]>>,
    /// Son konuşan; toplantı dökümlerinde yalnız etikette yazar (`<v Ayşe>`).
    speaker: &'a mut String,
}

pub(super) fn is_setting(word: &str) -> bool {
    let name = word.split_once(':').map_or("", |w| w.0);
    ["align", "line", "position", "region", "size", "vertical"].contains(&name)
}

/// `line:` ayarı: yüzde olarak ya da üstten (eksiyse alttan) satır sayısı. Sağa ve sola yaslama
/// (YouTube'da her satırda vardır) taşınmaz.
pub(super) fn place(settings: &str) -> u8 {
    let value = |s: &str| {
        let v = s.strip_prefix("line:")?.split(',').next()?;
        match v.strip_suffix('%') {
            Some(p) => p.parse::<f64>().ok(),
            None => v
                .parse::<f64>()
                .ok()
                .map(|n| if (0.0..6.0).contains(&n) { 0.0 } else { 100.0 }),
        }
    };
    match settings.split_whitespace().find_map(value) {
        Some(p) if p < 34.0 => 8,
        Some(p) if p < 67.0 => 5,
        _ => BOTTOM,
    }
}

/// Satırdaki etiketler; sözcüklere süre verilmiş mi (`<00:00:01.500>`).
fn markup(pen: &mut Pen, open: &mut Open, line: &str) -> bool {
    let mut timed = false;
    let last = line.rfind('>').unwrap_or(0);
    let mut rest = line;
    while let Some(i) = rest.find(['<', '&']) {
        pen.write(&rest[..i]);
        rest = &rest[i..];
        let used = if rest.starts_with('&') {
            entity(rest).map(|(c, n)| {
                pen.write(c.encode_utf8(&mut [0; 4]));
                n
            })
        } else {
            let known = |c: char| c.is_ascii_alphanumeric() || c == '/';
            let closed = line.len() - rest.len() < last;
            let named = closed && rest[1..].starts_with(known);
            let end = named.then(|| rest.find('>')).flatten();
            end.map(|end| {
                timed |= rest[1..].starts_with(|c: char| c.is_ascii_digit());
                tag(&rest[1..end], pen, open);
                end + 1
            })
        };
        let used = used.unwrap_or_else(|| {
            pen.write(&rest[..1]);
            1
        });
        rest = &rest[used..];
    }
    pen.write(rest);
    timed
}

/// Sayfaya özgü sınıflar ve dil gösterilmez.
fn tag(inner: &str, pen: &mut Pen, open: &mut Open) {
    let (on, inner) = match inner.strip_prefix('/') {
        Some(t) => (false, t),
        None => (true, inner),
    };
    let mut names = inner
        .split(char::is_whitespace)
        .next()
        .unwrap_or("")
        .split('.');
    match names.next().unwrap_or("") {
        "b" => pen.look.bold = on,
        "i" => pen.look.italic = on,
        "u" => pen.look.underline = on,
        "c" if on => {
            open.colors.push(pen.look.color);
            let named = |n: &str| NAMED.iter().find(|(k, _)| *k == n).map(|c| c.1);
            pen.look.color = names.find_map(named).or(pen.look.color);
        }
        "c" => pen.look.color = open.colors.pop().flatten(),
        // Konuşan değişince adı yazılır.
        "v" if on => {
            let name = inner
                .split_once(char::is_whitespace)
                .map_or("", |n| n.1.trim());
            if !name.is_empty() && name != open.speaker {
                pen.write(name);
                pen.write(": ");
                name.clone_into(open.speaker);
            }
        }
        // Okunuş (furigana) yazının ardından ayraç içinde.
        "rt" => pen.write(if on { "(" } else { ")" }),
        _ => {}
    }
}

/// YouTube'un kendiliğinden yazdığı altyazı ekranda kayar: her satır önce alttaki yeni, sonra üstteki eski satır
/// olarak yinelenir. Hemen ardından gelen altyazının başındaki, zaten görünmüş satır atılır ve süresi aslına
/// eklenir.
fn unrolled(cues: Vec<Cue>) -> Vec<Cue> {
    /// YouTube'un altyazıları bitişiktir; araya en çok birkaç kare girer.
    const GAP: u64 = 100;
    let mut out: Vec<Cue> = vec![];
    // Son görünen satır; altyazısı atılmış olsa da.
    let mut shown = (0, String::new());
    for mut c in cues {
        let again = c.start <= shown.0 + GAP
            && c.lines
                .first()
                .is_some_and(|l| !shown.1.is_empty() && bare(l) == shown.1);
        if let Some(l) = c.lines.last() {
            shown = (c.end, bare(l));
        }
        if again {
            c.lines.remove(0);
        }
        match out.last_mut() {
            Some(before) if again && c.lines.is_empty() => before.end = before.end.max(c.end),
            _ => out.push(c),
        }
    }
    out
}

/// Metin ve hiçbir görünüşün dışarıda kalmadığı.
pub(super) fn write(cues: &[Cue]) -> (String, bool) {
    let whole = Cell::new(true);
    let name = |c: [u8; 3]| NAMED.iter().find(|n| n.1 == c).map(|n| n.0);
    let tags = |l: &Look| {
        let color = l.color.and_then(name);
        if l.strike || l.color.is_some() && color.is_none() {
            whole.set(false);
        }
        let class = format!("<c.{}>", color.unwrap_or(""));
        let on = [
            (l.bold, "<b>", "</b>"),
            (l.italic, "<i>", "</i>"),
            (l.underline, "<u>", "</u>"),
            (color.is_some(), class.as_str(), "</c>"),
        ];
        let on = on.iter().filter(|t| t.0);
        (
            on.clone().map(|t| t.1).collect(),
            on.rev().map(|t| t.2).collect(),
        )
    };
    let text = |t: &str| {
        t.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let mut out = String::from("WEBVTT\n\n");
    for c in cues {
        let _ = write!(out, "{} --> {}", time(c.start, '.'), time(c.end, '.'));
        out += match c.place {
            7..=9 => " line:0",
            4..=6 => " line:50%",
            _ => "",
        };
        out += match c.place % 3 {
            1 => " align:start",
            0 => " align:end",
            _ => "",
        };
        let _ = write!(out, "\n{}\n\n", body(c, "\n", text, tags));
    }
    (out, whole.get())
}
