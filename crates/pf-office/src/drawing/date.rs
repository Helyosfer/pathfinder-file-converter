//! Kendiliğinden yenilenen tarih ve saat alanları (`a:fld type="datetime…"`). PowerPoint bunlara
//! yazdırıldığı günü basar. Biçim dile göre değişir ama dosyada yazılı değildir: kayıtlı son yazıdan
//! okunur. Anlaşılmayan yazı olduğu gibi kalır.

use std::fmt::Write;

use crate::xlsx::numfmt::{date_word, number};
use crate::{Locale, Moment};

/// `kind`: alanın türü, `old`: kayıtlı yazısı, `lang`: dili (`en-US`).
pub(super) fn renew(kind: &str, old: &str, lang: &str, now: Moment) -> Option<String> {
    if !kind.starts_with("datetime") || old.len() > 100 {
        return None;
    }
    let (code, locale) = code(old, lang.eq_ignore_ascii_case("en-US"))?;
    Some(number(now.serial(), &code, locale, false).text)
}

/// Yazının sayı biçimi (`d mmmm yyyy`) ve ay adlarının dili. `american`: önce ay yazılır.
fn code(old: &str, american: bool) -> Option<(String, Locale)> {
    let tokens = split(old);
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let timed = |i: usize| {
        let colon = |j: usize| tokens.get(j) == Some(&":");
        i > 0 && colon(i - 1) || colon(i + 1)
    };
    let mut words = vec![""; tokens.len()];
    let mut locale = Locale::En;
    for (i, t) in tokens.iter().enumerate() {
        if t.starts_with(char::is_alphabetic) {
            let (code, l) = name(t)?;
            words[i] = code;
            if l == Locale::Tr {
                locale = l;
            }
        }
    }
    let named = words.iter().any(|w| w.starts_with("mmm"));
    let half = words.contains(&"AM/PM");
    let numbers = |time: bool| -> Vec<usize> {
        let all = 0..tokens.len();
        all.filter(|i| digits(tokens[*i]) && timed(*i) == time)
            .collect()
    };
    let (dates, times) = (numbers(false), numbers(true));
    let value = |i: usize| tokens[i].parse::<u32>().unwrap_or(0);
    let order = match (dates.as_slice(), named) {
        ([], _) if !times.is_empty() => "",
        ([_], true) => "y",
        ([a, _], true) if tokens[*a].len() == 4 => "yd",
        ([_, _], true) => "dy",
        ([a, _, _], false) if tokens[*a].len() == 4 => "ymd",
        ([a, b, _], false) => match (value(*a) > 12, value(*b) > 12) {
            (true, false) => "dmy",
            (false, true) => "mdy",
            _ if american => "mdy",
            _ => "dmy",
        },
        _ => return None,
    };
    // Başa sıfır, ancak bir haneli gün ya da ay da iki haneyle yazılmışsa konur; belli değilse dile
    // bakılır.
    let short = || dates.iter().map(|i| tokens[*i]).filter(|t| t.len() < 3);
    let zero = short().all(|t| t.len() == 2)
        && (short().any(|t| t.starts_with('0')) || !american && !named);
    let mut out = String::new();
    for (i, t) in tokens.iter().enumerate() {
        if let Some(k) = dates.iter().position(|d| *d == i) {
            out += match order.as_bytes()[k] {
                b'y' if t.len() == 4 => "yyyy",
                b'y' => "yy",
                b'm' if zero => "mm",
                b'm' => "m",
                _ if zero => "dd",
                _ => "d",
            };
        } else if let Some(k) = times.iter().position(|d| *d == i) {
            let hour = if t.len() == 2 && !half { "hh" } else { "h" };
            out += [hour, "mm", "ss"].get(k)?;
        } else if !words[i].is_empty() {
            out += words[i];
        } else {
            let _ = write!(out, "\"{}\"", t.replace('"', ""));
        }
    }
    Some((out, locale))
}

/// Ay, gün ya da öğleden önce/sonra adının biçimdeki karşılığı ve dili.
fn name(word: &str) -> Option<(&'static str, Locale)> {
    match word {
        "AM" | "PM" => Some(("AM/PM", Locale::En)),
        _ => date_word(word),
    }
}

/// Sayılar, sözcükler ve aradakiler.
fn split(s: &str) -> Vec<&str> {
    let kind = |c: char| match c {
        c if c.is_ascii_digit() => 0,
        c if c.is_alphabetic() => 1,
        ':' => 2,
        _ => 3,
    };
    let mut out = vec![];
    let (mut from, mut last) = (0, None);
    for (i, c) in s.char_indices() {
        if last.is_some_and(|k| k != kind(c)) {
            out.push(&s[from..i]);
            from = i;
        }
        last = Some(kind(c));
    }
    if from < s.len() {
        out.push(&s[from..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_renewed_in_the_form_they_were_written() {
        let now = Moment {
            year: 2026,
            month: 9,
            day: 7,
            hour: 16,
            minute: 5,
            second: 3,
        };
        for (old, lang, new) in [
            ("6/29/2021", "en-US", "9/7/2026"),
            ("06/29/2021", "en-US", "09/07/2026"),
            ("2/3/2021", "en-US", "9/7/2026"),
            ("10/11/2021", "en-GB", "07/09/2026"),
            ("29.06.2021", "tr-TR", "07.09.2026"),
            ("2021-06-29", "sv-SE", "2026-09-07"),
            (
                "Tuesday, June 29, 2021",
                "en-US",
                "Monday, September 7, 2026",
            ),
            ("10 November 2026", "en-GB", "7 September 2026"),
            ("29 Haziran 2021 Salı", "tr-TR", "7 Eylül 2026 Pazartesi"),
            ("29-Jun-21", "en-US", "7-Sep-26"),
            ("June 21", "en-US", "September 26"),
            ("15:35:09", "en-IN", "16:05:03"),
            ("3:35 PM", "en-IN", "4:05 PM"),
            ("6/29/2021 3:35 PM", "en-US", "9/7/2026 4:05 PM"),
        ] {
            assert_eq!(renew("datetime1", old, lang, now).as_deref(), Some(new));
        }
        // Bilinmeyen ay adı, eksik tarih ve tarih olmayan alan kayıtlı yazısıyla kalır.
        for old in ["29 juin 2021", "17", "", "2021", "‹#›"] {
            assert_eq!(renew("datetime1", old, "fr-FR", now), None, "{old}");
        }
        assert_eq!(renew("slidenum", "6/29/2021", "en-US", now), None);
    }
}
