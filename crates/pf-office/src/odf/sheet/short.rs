//! Biçimi verilmemiş sayının dar sütundaki yazılışı.

/// Yuvarlanmış sayının hücreyi aşabileceği pay, punto.
const SLACK: f64 = 0.4;

/// Dosyadaki yazı hücrenin iç genişliğini ne kadar aşabilir? Biçimi verilmemiş tam sayı kenar
/// boşluğuna da girer; öteki sayılarda pay yoktur.
pub(super) fn slack(shown: &str, general: bool) -> f64 {
    let whole = shown.bytes().all(|b| b.is_ascii_digit() || b == b'-');
    if general && whole {
        1.7
    } else {
        0.05
    }
}

/// `v`nin `room` genişliğine sığan yazılışı: önce ondalıkları azalır, tam kısmı da sığmazsa üslü
/// yazılır; o da sığmazsa `None`. `shown`: dosyadaki yazı; ondalık işareti oradan alınır, düz bir
/// sayı değilse (tarih …) dokunulmaz. Kural LibreOffice'in çıktısından ölçülmüştür.
pub(super) fn shorten(
    v: f64,
    shown: &str,
    room: f64,
    wide: impl Fn(&str) -> f64,
) -> Option<String> {
    if !v.is_finite() || shown.replace(',', ".").parse::<f64>().is_err() {
        return None;
    }
    let point = if shown.contains(',') { "," } else { "." };
    let sign = if v < 0.0 { "-" } else { "" };
    let digit = wide("0").max(0.1);
    let room = room - if v < 0.0 { wide("-") } else { 0.0 };
    // `lead` rakamdan sonra kaç ondalık sığar? İlk ondalığın noktası da bir rakam yeri ister.
    let places = |room: f64, whole: usize, lead: usize| {
        if (room / digit) as usize >= lead + 2 {
            (((room - wide(point)) / digit) as usize)
                .saturating_sub(whole)
                .min(15)
        } else {
            0
        }
    };
    let tidy = |t: String| match t.split_once('.') {
        Some((whole, part)) => match part.trim_end_matches('0') {
            "" => whole.to_owned(),
            p => format!("{whole}{point}{p}"),
        },
        None => t,
    };
    // Tam ortadaki sayı yukarı yuvarlansın (0,25 → 0,3).
    let a = v.abs() * (1.0 + 4.0 * f64::EPSILON);
    if (1e-4..1e15).contains(&a) {
        let whole = format!("{a:.0}").len();
        let t = tidy(format!(
            "{a:.*}",
            places(room, whole, if a < 1.0 { 0 } else { whole })
        ));
        if wide(&t) <= room + SLACK {
            return Some(format!("{sign}{t}"));
        }
    }
    let text = |d: usize| {
        let t = format!("{a:.d$e}");
        let (lead, exp) = t.split_once('e').unwrap_or((&t, "0"));
        let (s, exp) = exp.strip_prefix('-').map_or(('+', exp), |e| ('-', e));
        (tidy(lead.to_owned()), format!("E{s}{exp:0>2}"))
    };
    let (_, exp) = text(0);
    let (t, exp) = text(places(room - wide(&exp), 1, 1));
    let t = t + &exp;
    (wide(&t) <= room + SLACK).then(|| format!("{sign}{t}"))
}

#[cfg(test)]
mod tests {
    use super::shorten;

    /// Liberation Sans 10; genişlikler LibreOffice'e yazdırılan sütunların yazı alanıdır.
    #[test]
    fn numbers_lose_decimals_until_they_fit() {
        let wide = |t: &str| {
            t.chars()
                .map(|c| match c {
                    '.' | ',' => 2.78,
                    '-' => 3.33,
                    'E' => 6.67,
                    '+' => 5.84,
                    _ => 5.56,
                })
                .sum()
        };
        let run = |v: f64, room: f64| {
            shorten(v, &v.to_string(), room, wide).unwrap_or_else(|| "#".into())
        };
        for (room, texts) in [
            (15.01, ["0.3", "#", "#", "-1", "#"]),
            (20.68, ["0.33", "#", "#", "-0.7", "#"]),
            (26.35, ["0.333", "1235", "#", "-0.67", "1E-05"]),
            (32.02, ["0.3333", "1235", "1E+11", "-0.667", "1E-05"]),
            (
                43.35,
                ["0.333333", "1234.568", "1.23E+11", "-0.66667", "1.23E-05"],
            ),
            (
                62.01,
                [
                    "0.333333333",
                    "1234.56789",
                    "1.23457E+11",
                    "-0.666666667",
                    "1.23457E-05",
                ],
            ),
        ] {
            let v = [
                1.0 / 3.0,
                1_234.567_890_123_4,
                123_456_789_012.0,
                -2.0 / 3.0,
                0.000_012_345_678,
            ];
            assert_eq!(v.map(|v| run(v, room)), texts, "{room}");
        }
        assert_eq!(
            shorten(0.5, "0,5000000", 20.0, wide).as_deref(),
            Some("0,5")
        );
        assert_eq!(run(0.25, 15.0), "0.3");
        assert_eq!(run(-1234.5, 30.0), "-1235");
        // Tarih ve saat sayı gibi kısaltılmaz.
        assert_eq!(shorten(45000.0, "2023-03-15", 30.0, wide), None);
        assert_eq!(shorten(f64::INFINITY, "1", 30.0, wide), None);
    }
}
