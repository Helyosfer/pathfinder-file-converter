//! Düz metin: yazarken her altyazı bir satır; okurken satırların başındaki süreler (YouTube dökümü, şarkı sözü).

use pf_core::timing::{separated, stamp, stamped};

use super::{bare, join_repeats, Cue, Look, Pen, Run, Track, BOTTOM, HOLD};
use crate::ConvertError;

/// Rahat okuma hızı: uzun yazı okunacak kadar durur.
const LETTERS_PER_SECOND: u64 = 15;

/// Başlangıç ve yazılmışsa bitiş.
type Times = (u64, Option<u64>);

pub(super) fn read(text: &str) -> Result<Track, ConvertError> {
    let lines: Vec<&str> = text.lines().collect();
    let timed = stamped(text);
    if timed.is_empty() {
        return Err(ConvertError::NoTimes);
    }
    // Saatten sonraki çizgi hemen her satırda varsa ayırıcıdır, birkaçında varsa konuşmanın çizgisidir.
    let beside = timed.iter().filter_map(|i| Some(stamp(lines[*i])?.2));
    let beside: Vec<&str> = beside.filter(|t| !t.is_empty()).collect();
    let dashed = beside.iter().filter(|t| separated(t).is_some()).count();
    let dashed = dashed * 5 > beside.len() * 4;
    let mut track = Track::default();
    // Sıkıştırılmış şarkı sözünde satırın birkaç zamanı olur: `[00:21][00:45]nakarat`.
    let mut said: Vec<(Vec<Times>, Pen)> = vec![];
    let mut timed = timed.into_iter().peekable();
    for (i, line) in lines.iter().enumerate() {
        let mut times = vec![];
        let mut rest = line.trim();
        let mut more = timed.next_if_eq(&i).is_some();
        while let Some((start, end, after)) = stamp(rest).filter(|_| more) {
            more = rest.starts_with(['[', '(']) && after.starts_with(['[', '(']);
            times.push((start, end));
            rest = after;
        }
        if dashed && !times.is_empty() {
            rest = separated(rest).unwrap_or(rest);
        }
        match said.last_mut() {
            _ if !times.is_empty() => {
                let mut pen = Pen::default();
                pen.write(rest);
                said.push((times, pen));
            }
            Some((_, pen)) => {
                pen.newline();
                pen.write(rest);
            }
            None => track.untimed |= !rest.is_empty(),
        }
    }
    let mut cues: Vec<Cue> = vec![];
    for (times, pen) in said {
        let lines = pen.finish();
        cues.extend(times.into_iter().map(|(start, end)| Cue {
            start,
            end: end.unwrap_or(start),
            place: BOTTOM,
            lines: lines.clone(),
        }));
    }
    cues.sort_by_key(|c| c.start);
    for c in cues {
        match track.cues.last_mut() {
            // Aynı anda başlayan satırlar bir aradadır.
            Some(before) if before.start == c.start => {
                before.lines.extend(c.lines);
                before.end = before.end.max(c.end);
            }
            _ => track.cues.push(c),
        }
    }
    let mut next = u64::MAX;
    for c in track.cues.iter_mut().rev() {
        if c.end <= c.start {
            let letters = c.lines.iter().flatten().map(|r| r.text.chars().count());
            let hold = letters.sum::<usize>() as u64 * 1000 / LETTERS_PER_SECOND;
            c.end = next.min(c.start + hold.max(HOLD));
        }
        next = c.start;
    }
    Ok(track)
}

pub(super) fn write(cues: &[Cue]) -> String {
    let said = |c: &Cue| {
        let words = |l: String| l.split_whitespace().collect::<Vec<_>>().join(" ");
        let lines: Vec<String> = c.lines.iter().map(|l| words(bare(l))).collect();
        // Karşılıklı konuşmada herkes kendi satırındadır.
        let text = match lines.iter().any(|l| l.starts_with(['-', '–', '—'])) {
            true => lines.join("\n"),
            false => lines.join(" "),
        };
        let look = Look::default();
        Cue {
            place: BOTTOM,
            lines: vec![vec![Run { text, look }]],
            ..*c
        }
    };
    // Görünüşü ya da yeri başka olan katmanlar burada aynı sözdür.
    let said = join_repeats(cues.iter().map(said).collect());
    said.iter().map(|c| bare(&c.lines[0]) + "\n").collect()
}
