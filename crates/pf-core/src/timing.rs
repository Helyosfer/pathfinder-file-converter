//! Altyazı dosyalarındaki ve süreli metinlerdeki saatler.

/// Satırın başındaki saat (milisaniye) ve ardından gelen yazı: `1:02:03,4`, `02:03.400`, `0:05`.
pub fn clock(s: &str) -> Option<(u64, &str)> {
    let mut rest = s;
    let mut parts: Vec<u64> = vec![];
    loop {
        let n = digits(rest);
        let (value, after) = (rest[..n].parse().ok()?, &rest[n..]);
        // Baştaki sayının sınırı yoktur (`75:30`); ötekiler en çok 59'dur.
        if n > 9 || !parts.is_empty() && (n > 2 || value > 59) || parts.len() == 3 {
            return None;
        }
        parts.push(value);
        rest = after;
        match after.strip_prefix(':') {
            Some(more) if digits(more) > 0 => rest = more,
            // Saniye iki basamaktır; `3:2` bir skordur.
            _ if n == 2 && parts.len() > 1 => break,
            _ => return None,
        }
    }
    let (ms, rest) = with_fraction(&parts, rest, &[',', '.']);
    let joined = rest.starts_with(|c: char| c.is_alphanumeric());
    (!joined).then_some((ms, rest))
}

fn digits(s: &str) -> usize {
    s.bytes().take_while(u8::is_ascii_digit).count()
}

/// Saat, dakika, saniye ve ardından gelen kesir (`,5` yarım saniyedir).
fn with_fraction<'a>(parts: &[u64], rest: &'a str, marks: &[char]) -> (u64, &'a str) {
    let whole = parts.iter().fold(0, |t, p| t * 60 + p) * 1000;
    let more = rest.strip_prefix(marks).unwrap_or("");
    let n = digits(more);
    if n == 0 {
        return (whole, rest);
    }
    let digit = |(b, scale)| u64::from(b - b'0') * scale;
    let part: u64 = more[..n].bytes().zip([100, 10, 1]).map(digit).sum();
    (whole + part, &more[n..])
}

/// Yeri saat olduğunu zaten söyleyen (`-->` yanında, ASS sütununda) saat. Elle ya da betikle yazılmış
/// dosyalarda basamağı eksik, fazla, 60'ı aşmış ya da kesri iki noktayla ayrılmış olabilir (`00:00:9`,
/// `00:0:025`, `00:00:64`, `00:00:01:500`).
fn loose(s: &str) -> Option<(u64, &str)> {
    let mut rest = s;
    let mut parts: Vec<u64> = vec![];
    loop {
        rest = rest.trim_start();
        let n = digits(rest);
        if n > 9 {
            return None;
        }
        parts.push(rest[..n].parse().ok()?);
        rest = &rest[n..];
        match rest.strip_prefix(':') {
            Some(more) if parts.len() < 3 => rest = more,
            _ => break,
        }
    }
    (parts.len() > 1).then(|| with_fraction(&parts, rest, &[',', '.', ':']))
}

/// Yalnız böyle bir saatten oluşan yazı. Eksi zaman (fazla öne kaydırılmış dosya) sıfırdır.
pub fn alone(s: &str) -> Option<u64> {
    let s = s.trim();
    let (ms, rest) = loose(s.trim_start_matches('-'))?;
    let ms = if s.starts_with('-') { 0 } else { ms };
    rest.trim().is_empty().then_some(ms)
}

/// SRT ve WebVTT'nin zaman satırı (`00:00:01,000 --> 00:00:02,500`): başlangıç, bitiş, kalan yazı.
/// Altyazının numarası aynı satırda olabilir (`1 00:00:01,000 --> …`).
pub fn range(line: &str) -> Option<(u64, u64, &str)> {
    let (before, after) = line.split_once("-->")?;
    let start = opening(before)?;
    let (end, rest) = loose(after)?;
    Some((start, end, rest.trim()))
}

/// Okun solundaki saat; önünde altyazının numarası olabilir.
fn opening(before: &str) -> Option<u64> {
    let before = before.trim();
    let numbered = || {
        let (number, time) = before.split_once(char::is_whitespace)?;
        alone(time).filter(|_| digits(number) == number.len())
    };
    alone(before).or_else(numbered)
}

/// Elle yazılırken bozulmuş olabilen zaman satırı: oku `->` ya da `--&gt;`, bir yanı okunmaz
/// (`00v03:00,128 --> 00:03:05,456`). Okunmayan başlangıç önceki altyazının (`last`) bitişidir; okunmayan bitiş
/// başlangıçla aynı döner.
pub fn mended(line: &str, last: (u64, u64)) -> Option<(u64, u64, &str)> {
    if let Some(whole) = range(line) {
        return Some(whole);
    }
    let arrows = ["-->", "--&gt;", "->"];
    let (arrow, (before, after)) = arrows
        .iter()
        .find_map(|a| Some((*a, line.split_once(a)?)))?;
    // Yazıdaki bir oktan ayıran, yanındaki uzun saattir.
    let long = |s: &str| s.bytes().filter(u8::is_ascii_digit).count() > 4;
    match (opening(before), loose(after)) {
        (Some(start), Some((end, rest))) => Some((start, end, rest.trim())),
        _ if arrow == "->" || !long(before) => None,
        (Some(start), None) => {
            let clock = |c: char| c.is_ascii_digit() || c.is_whitespace() || ":,.".contains(c);
            Some((start, start, after.trim_start_matches(clock).trim_end()))
        }
        (None, Some((end, rest))) => {
            let fits = |t: &u64| (last.0..end).contains(t);
            let part = loose(before).map(|p| p.0).filter(fits);
            Some((part.unwrap_or(last.1.min(end)), end, rest.trim()))
        }
        (None, None) => None,
    }
}

/// Süreli metnin satırı: başlangıç, yazılmışsa bitiş, yazı (önündeki çizgiyle; bkz. [`separated`]).
/// `0:05 merhaba`, `[00:12.34] merhaba`, `0:01 - 0:05 merhaba`.
pub fn stamp(line: &str) -> Option<(u64, Option<u64>, &str)> {
    let line = line.trim();
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some(inner) = line.strip_prefix(open) {
            let (start, rest) = clock(inner)?;
            let (end, rest) = until(start, rest).unwrap_or((None, rest));
            return Some((start, end, rest.strip_prefix(close)?.trim()));
        }
    }
    let (start, rest) = clock(line)?;
    if let Some((end, rest)) = until(start, rest) {
        return Some((start, end, rest.trim()));
    }
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some((start, None, rest.trim_start()))
}

/// Saatle yazının arasına çizgi konmuşsa (`00:01:02 - merhaba`) yalnız yazı.
pub fn separated(text: &str) -> Option<&str> {
    let after = text.strip_prefix(DASHES).or(text.strip_prefix('|'))?;
    (after.is_empty() || after.starts_with(char::is_whitespace)).then(|| after.trim_start())
}

const DASHES: [char; 3] = ['-', '–', '—'];

/// Çizgiden sonraki ikinci saat, başlangıçtan önce değilse bitiştir; aynıysa bilinmiyor demektir.
fn until(start: u64, rest: &str) -> Option<(Option<u64>, &str)> {
    let rest = rest.trim_start().strip_prefix(DASHES)?.trim_start();
    let (end, rest) = clock(rest)?;
    let apart =
        rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || "])".contains(c));
    (apart && end >= start).then_some((Some(end).filter(|e| *e > start), rest))
}

/// Düz metindeki zaman satırlarının sıra numaraları; altyazı yapılacak kadar (en az iki) değilse boş. Ayraçsız
/// saatler hep ileri gider: sıraya uymayan tek tük satır saatle başlayan bir cümledir, uymayan çoksa metin ders
/// programı ya da günlüktür. Ayraçlılar şarkı sözünde karışık sırada olabilir.
pub fn stamped(text: &str) -> Vec<usize> {
    let (mut lines, mut bare) = (vec![], vec![]);
    for (i, l) in text.lines().enumerate() {
        match stamp(l) {
            Some(_) if l.trim_start().starts_with(['[', '(']) => lines.push(i),
            Some((start, ..)) => bare.push((i, start)),
            None => {}
        }
    }
    let kept = rising(&bare);
    if kept.len() * 5 < bare.len() * 4 || kept.len() + lines.len() < 2 {
        return vec![];
    }
    lines.extend(kept);
    lines.sort_unstable();
    lines
}

/// Zamanı geri gitmeyen en uzun dizinin satırları.
fn rising(stamps: &[(usize, u64)]) -> Vec<usize> {
    // `ends[n]`: n + 1 uzunluktaki dizilerden en erken bitenin son öğesi; `before`: öğenin dizideki öncülü.
    let (mut ends, mut before): (Vec<usize>, Vec<Option<usize>>) = (vec![], vec![]);
    for (i, (_, ms)) in stamps.iter().enumerate() {
        let n = ends.partition_point(|e| stamps[*e].1 <= *ms);
        before.push(n.checked_sub(1).map(|p| ends[p]));
        match ends.get_mut(n) {
            Some(e) => *e = i,
            None => ends.push(i),
        }
    }
    let back = std::iter::successors(ends.last().copied(), |i| before[*i]);
    let mut lines: Vec<usize> = back.map(|i| stamps[i].0).collect();
    lines.reverse();
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_are_read_from_the_start_of_the_text() {
        for (text, ms, rest) in [
            ("00:00:01,000", 1_000, ""),
            ("1:02:03.45 x", 3_723_450, " x"),
            ("02:03.400", 123_400, ""),
            ("0:05 merhaba", 5_000, " merhaba"),
            ("100:00:00,000", 360_000_000, ""),
            ("75:30", 4_530_000, ""),
            // Virgülden sonra ne kadar basamak varsa o kadarı saniyenin kesridir.
            ("0:00:01,5", 1_500, ""),
            ("0:00:01,12345", 1_123, ""),
            // Nokta cümlenin sonuysa saate karışmaz.
            ("0:05. Merhaba", 5_000, ". Merhaba"),
        ] {
            assert_eq!(clock(text), Some((ms, rest)), "{text}");
        }
        for text in [
            "",
            "merhaba",
            "12",
            "1:2",
            "1:60",
            "1:02:60",
            "1:60:00",
            ":05",
            "0:05x",
            "0:055",
            "1:2:03:04",
            "99999999999999999999:00:00",
        ] {
            assert_eq!(clock(text), None, "{text}");
        }
    }

    #[test]
    fn ranges() {
        assert_eq!(
            range("00:00:01,000 --> 00:00:02,500"),
            Some((1_000, 2_500, ""))
        );
        assert_eq!(
            range("  0:01.5-->0:02.5  line:0 "),
            Some((1_500, 2_500, "line:0"))
        );
        let old = "00:00:01,000 --> 00:00:02,000  X1:100 X2:200";
        assert_eq!(range(old), Some((1_000, 2_000, "X1:100 X2:200")));
        // Elle yazılmış dosyalardan: okun iki yanındaki saat bozuk yazılsa da saattir.
        for (line, start, end) in [
            ("00:00:9,000 --> 00:00:15,000", 9_000, 15_000),
            ("00:0:025,000 --> 00:00:30,000", 25_000, 30_000),
            ("00:00:60,000 --> 00:00:64,000", 60_000, 64_000),
            ("00:00:01 --> 00:00:02", 1_000, 2_000),
            ("00:00:01,000 --> 00:00: 2,000", 1_000, 2_000),
            ("12 00:00:01,000 --> 00:00:02,000", 1_000, 2_000),
            ("00:00:01:500 --> 00:00:02:000", 1_500, 2_000),
            ("-00:00:01,500 --> 00:00:02,000", 0, 2_000),
        ] {
            assert_eq!(range(line), Some((start, end, "")), "{line}");
        }
        for line in [
            "",
            "-->",
            "0:01 --> ",
            "0:01 -> 0:02",
            "x 0:01 --> 0:02",
            "a --> b",
        ] {
            assert_eq!(range(line), None, "{line}");
        }
    }

    /// Gerçek dosyalardaki yazım hataları: 609 dosyanın 9'unda vardı.
    #[test]
    fn a_damaged_time_line_is_still_a_time_line() {
        let last = (170_000, 180_000);
        for (line, start, end, beside) in [
            ("00:03:01,000 --> 00:03:02,000 x", 181_000, 182_000, "x"),
            // Okunamayan başlangıç: öncekinin bitişi.
            ("00v03:00,128 --> 00:03:05,456", 180_000, 185_456, ""),
            ("00:05,58,100 --> 00:06:37,000", 180_000, 397_000, ""),
            (
                ":48:55.000 --> 00:49:00.500ベルゲン",
                180_000,
                2_940_500,
                "ベルゲン",
            ),
            // Okunan kısmı sıraya uyuyorsa o.
            ("00:02:52,لاحتمال --> 00:03:05,100", 172_000, 185_100, ""),
            // Okunamayan bitiş boş kalır.
            ("00:03:39,389 --> 40,781", 219_389, 219_389, ""),
            ("00:03:39,389 -->", 219_389, 219_389, ""),
            // Web sayfasından kopyalanmış ya da eksik yazılmış ok.
            ("00:03:01,957 --&gt; 00:03:04,427", 181_957, 184_427, ""),
            ("00:03:01,000 -> 00:03:04,000", 181_000, 184_000, ""),
        ] {
            assert_eq!(mended(line, last), Some((start, end, beside)), "{line}");
        }
        for line in [
            "Bak --> 12:30",
            "12:30 --> okul",
            "<!--burası-->",
            "a -> b",
            "00:03:01,000 -> okul",
            "00:03:01,000",
        ] {
            assert_eq!(mended(line, last), None, "{line}");
        }
    }

    #[test]
    fn stamps() {
        for (line, ms, text) in [
            ("0:05 merhaba", 5_000, "merhaba"),
            ("[00:12.34] merhaba", 12_340, "merhaba"),
            ("[00:12.34]merhaba", 12_340, "merhaba"),
            ("(1:02:03)", 3_723_000, ""),
            ("  00:01:02 - Ali: merhaba", 62_000, "- Ali: merhaba"),
            ("0:05\tmerhaba", 5_000, "merhaba"),
            ("0:07", 7_000, ""),
            ("0:07 – -5 derece", 7_000, "– -5 derece"),
            ("0:07 - 0:07 kısa", 7_000, "kısa"),
        ] {
            assert_eq!(stamp(line), Some((ms, None, text)), "{line}");
        }
        for (line, end, text) in [
            ("0:01 - 0:05 merhaba", 5_000, "merhaba"),
            ("[0:01 – 0:05] merhaba", 5_000, "merhaba"),
            ("0:01-0:05", 5_000, ""),
        ] {
            assert_eq!(stamp(line), Some((1_000, Some(end), text)), "{line}");
        }
        // Çizgiden sonraki saat yazıdansa bitiş değildir.
        assert_eq!(
            stamp("0:01 - 9:30'da gel"),
            Some((1_000, None, "- 9:30'da gel"))
        );
        assert_eq!(
            stamp("0:05 - 0:01 geri"),
            Some((5_000, None, "- 0:01 geri"))
        );
        assert_eq!(separated("- Ali: merhaba"), Some("Ali: merhaba"));
        assert_eq!(separated("– -5 derece"), Some("-5 derece"));
        assert_eq!((separated("-5 derece"), separated("Ali")), (None, None));
        for line in [
            "merhaba 0:05",
            "[0:05 merhaba",
            "0:05'te geldi",
            "[14:05, 12.03.2024] Ali: selam",
            "3:2 kazandık",
        ] {
            assert_eq!(stamp(line), None, "{line}");
        }
    }

    #[test]
    fn only_a_timed_text_has_stamps() {
        assert_eq!(stamped("0:00\ngiriş\n0:05\ndevam\n"), [0, 2]);
        assert_eq!(stamped("[00:01] a\r\n[00:01] b\r\n"), [0, 1]);
        assert!(stamped("toplantı 0:05 sürdü\n14:30 başladı\n").is_empty());
        assert!(stamped("0:05 tek satır").is_empty());
        // Saatler ileri geri gidiyorsa bu bir konuşma dökümü değildir.
        assert!(stamped("9:30 kahvaltı\n8:15 uyanış\n").is_empty());
        let days = "9:30 a\n12:00 b\n8:15 c\n13:00 d\n7:45 e\n14:00 f\n";
        assert!(stamped(days).is_empty());
        // Sıkıştırılmış şarkı sözü: nakaratın zamanları bir aradadır.
        let song = "[00:21.10][00:45.10]nakarat\n[00:12.00]kıta\n";
        assert_eq!(stamped(song), [0, 1]);
        // Saatle başlayan cümle sıraya uymaz; sonrakiler ondan etkilenmez.
        let talk = "0:01\na\n0:03\n12:30 iyi mi\n0:05\nb\n0:08\nc\n0:09\n0:02 geri\n0:11\n0:12\n0:14\n0:15\n0:16\n";
        assert_eq!(stamped(talk), [0, 2, 4, 6, 8, 10, 11, 12, 13, 14]);
        assert!(stamped("").is_empty());
    }
}
