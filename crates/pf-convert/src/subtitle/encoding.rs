//! Eski altyazıların harfleri. UTF-8 ve UTF-16 kesin anlaşılır; bölgesel kodlamalar (Türkçede
//! Windows-1254) harflerden tahmin edilir. Bilgisayarın ülkesi ipucu olarak kullanılmaz: ölçümde (15 dil, 500 gerçek
//! altyazı) yanlış ülke doğru tahmini bozuyordu, Lehçede 21 dosyanın 19'unu.

use std::borrow::Cow;

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8, WINDOWS_1250, WINDOWS_1252, WINDOWS_1254};

/// Metin ve dosyanın UTF-8 olarak yeniden yazılınca düzelecek olması. Okunamayan harfin yeri `\u{fffd}`dir.
pub(super) fn decode(bytes: &[u8]) -> (String, bool) {
    let bytes = match Encoding::for_bom(bytes) {
        Some((e, n)) if e == UTF_8 => &bytes[n..],
        Some((e, n)) => return (read(e, &bytes[n..]).into_owned(), true),
        None => bytes,
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return (mixed(bytes), true);
    };
    match repaired(text) {
        Some(t) => (t.trim_start_matches('\u{feff}').to_owned(), true),
        None => (text.to_owned(), false),
    }
}

/// Bütünüyle UTF-8 olmayan dosya. Başka bir dosyadan yapıştırılmış satır öbürlerinin harflerini bozmasın diye satır
/// satır okunur; yalnız bir iki baytı bozulmuş satır yine UTF-8'dir.
fn mixed(bytes: &[u8]) -> String {
    // UTF-8 olarak okunan ve okunamayan harflerin sayısı.
    let count = |line: &[u8]| {
        line.utf8_chunks().fold((0, 0), |(good, bad), c| {
            let letters = c.valid().chars().filter(|c| !c.is_ascii()).count();
            (good + letters, bad + usize::from(!c.invalid().is_empty()))
        })
    };
    let lines: Vec<(&[u8], (usize, usize))> = bytes
        .split_inclusive(|b| matches!(b, b'\n' | b'\r'))
        .map(|l| (l, count(l)))
        .collect();
    let healthy = lines.iter().filter(|(_, (good, bad))| good > bad).count();
    let broken = lines
        .iter()
        .filter(|(_, (good, bad))| *bad > 0 && bad >= good);
    // Uzak Doğu kodlamalarında tek tük satır rastlantıyla geçerli UTF-8 olur.
    if broken.count() > 5 * healthy {
        return read(guess(bytes), bytes).into_owned();
    }
    let foreign = |(good, bad): (usize, usize)| bad > good;
    let old: Vec<&[u8]> = lines.iter().filter(|l| foreign(l.1)).map(|l| l.0).collect();
    let e = guess(&old.concat());
    let line = |(line, letters): &(&[u8], (usize, usize))| match foreign(*letters) {
        true => read(e, line).into_owned(),
        false => String::from_utf8_lossy(line).into_owned(),
    };
    lines.iter().map(line).collect()
}

fn read<'a>(e: &'static Encoding, bytes: &'a [u8]) -> Cow<'a, str> {
    e.decode_without_bom_handling(bytes).0
}

/// Eski dosyanın kodlaması.
fn guess(bytes: &[u8]) -> &'static Encoding {
    if turkish(bytes, 1) {
        return WINDOWS_1254;
    }
    let mut d = EncodingDetector::new(Iso2022JpDetection::Deny);
    d.feed(bytes, true);
    match d.guess(None, Utf8Detection::Deny) {
        e if e == WINDOWS_1252 && hungarian(bytes) => WINDOWS_1250,
        e => e,
    }
}

/// Kısa Macarca metni tahminci Batı Avrupa'ya sayıyor ve `ő`, `ű` yerine `õ`, `û` çıkıyor. O harfleri kullanan
/// diller Macarcada olmayanları da kullanır (Portekizce `ã`, Estonca `ä`, Fransızca `à`).
fn hungarian(bytes: &[u8]) -> bool {
    let text = read(WINDOWS_1250, bytes);
    let mut letters = text.chars().filter(|c| c.is_alphabetic() && !c.is_ascii());
    let has = |any: &str| text.chars().any(|c| any.contains(c));
    has("őűŐŰ") && has("áíóöÁÍÓÖ") && letters.all(|c| "áéíóöőúüűÁÉÍÓÖŐÚÜŰ".contains(c))
}

/// Yanlış kodlamayla açılıp UTF-8 kaydedilmiş metnin aslı: `ÅŸarkÄ±` ve `þarký` → `şarkı`.
fn repaired(text: &str) -> Option<String> {
    let back = |e: &'static Encoding| {
        let (bytes, _, lost) = e.encode(text);
        (!lost && !bytes.is_ascii()).then_some(bytes)
    };
    let twice = |e| String::from_utf8(back(e)?.into_owned()).ok();
    twice(WINDOWS_1252)
        .or_else(|| twice(WINDOWS_1254))
        .or_else(|| {
            let bytes = back(WINDOWS_1252).filter(|b| turkish(b, 5))?;
            Some(read(WINDOWS_1254, &bytes).into_owned())
        })
}

/// Windows-1254 ile okununca Türkçe oluyor mu. Öbür diller bu harflerin dışına hemen çıkar (Almanca `ä`, Lehçe
/// `³`, Rumence `ã`, İzlandaca `æ`); İngilizce metindeki tek tük `Novotný` Türkçe harf sayılmaz.
/// `least`: Türkçeye özgü harflerden en az kaç tane olmalı.
fn turkish(bytes: &[u8], least: usize) -> bool {
    let text = read(WINDOWS_1254, bytes);
    let (mut letters, mut own, mut shared, mut foreign) = (0, 0, 0, 0);
    for c in text.chars() {
        match c {
            'ğ' | 'ı' | 'ş' | 'Ğ' | 'İ' | 'Ş' => own += 1,
            'ç' | 'ö' | 'ü' | 'â' | 'î' | 'û' | 'Ç' | 'Ö' | 'Ü' | 'Â' | 'Î' | 'Û' => {
                shared += 1
            }
            'a'..='z' | 'A'..='Z' => {}
            '¹' | '²' | '³' | '¿' | '\u{fffd}' => foreign += 1,
            _ if c.is_alphabetic() => foreign += 1,
            _ => continue,
        }
        letters += 1;
    }
    // Türkçe altyazıda bu altı harfin payı ortanca %7'dir; %3'ün altı tahminciye kalır.
    own >= least && own * 33 >= letters && foreign * 20 <= own + shared
}

#[cfg(test)]
mod tests {
    use super::*;
    use encoding_rs::{UTF_16LE, WINDOWS_1251};

    const TR: &str = "Şarkı söyleyen çığırtkan, İstanbul'da güneş doğarken ağladı.\nIşık söndü.";

    fn old(e: &'static Encoding, text: &str) -> Vec<u8> {
        let (bytes, _, lost) = e.encode(text);
        assert!(!lost);
        bytes.into_owned()
    }

    #[test]
    fn old_encodings_are_recognised() {
        let ru = "Здравствуйте, как у вас дела сегодня? Очень хорошо, спасибо.";
        let pl = "Cześć, jak się masz? Bardzo dobrze, dziękuję. Żółta łódź płynie.";
        let de = "Schöne Grüße aus München, die Straße ist überfüllt.";
        for (e, text) in [
            (WINDOWS_1254, TR),
            (WINDOWS_1251, ru),
            (WINDOWS_1250, pl),
            (WINDOWS_1252, de),
            (WINDOWS_1254, "1\n00:00:01,000 --> 00:00:02,000\nRecep Tayyip Erdoğan\n"),
            // Türkçe harfle aynı baytta duran bir ad.
            (WINDOWS_1252, "Mr. Novotný was not at home when we called him yesterday evening. We tried again in the morning, and his café was closed as well."),
            (WINDOWS_1252, "Það er gott að sjá þig aftur, hvernig hefur þú það í dag?"),
        ] {
            assert_eq!(decode(&old(e, text)), (text.to_owned(), true), "{}", e.name());
        }
    }

    #[test]
    fn healthy_files_stay_as_they_are() {
        for text in [
            TR,
            "ascii",
            "",
            "日本語",
            "Novotný",
            "Það er gott að sjá þig",
            "Ã la carte",
        ] {
            assert_eq!(decode(text.as_bytes()), (text.to_owned(), false));
            let marked = [b"\xEF\xBB\xBF", text.as_bytes()].concat();
            assert_eq!(decode(&marked), (text.to_owned(), false));
        }
    }

    #[test]
    fn wide_and_damaged_files_are_read() {
        let units: Vec<u8> = TR.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(
            decode(&[b"\xFF\xFE", &units[..]].concat()),
            (TR.to_owned(), true)
        );
        assert_eq!(UTF_16LE.name(), "UTF-16LE");
        // Bir baytı bozulmuş UTF-8.
        let mut bytes = TR.as_bytes().to_vec();
        bytes.push(0xFF);
        assert_eq!(decode(&bytes), (format!("{TR}\u{fffd}"), true));
    }

    /// Başka dosyadan yapıştırılmış satır ya da yarıda kesilmiş son harf öbür satırların harflerini bozmaz.
    #[test]
    fn one_bad_line_does_not_break_the_others() {
        let good = "♪ La la ♪\ncafé\nZoë\n♪ La ♪\n";
        let credit = "Çeviri: Işık Şahinoğlu, düzelten: Çağrı\n";
        let mixed = [
            good.as_bytes(),
            &old(WINDOWS_1254, credit),
            "son ♪\n".as_bytes(),
        ]
        .concat();
        assert_eq!(decode(&mixed), (format!("{good}{credit}son ♪\n"), true));
        let cut = &TR.as_bytes()[..TR.find("ş doğ").unwrap() + 1];
        let whole = &TR[..TR.find("ş doğ").unwrap()];
        assert_eq!(decode(cut), (format!("{whole}\u{fffd}"), true));
        let cut = [format!("{good}é son ").as_bytes(), b"\xc5"].concat();
        assert_eq!(decode(&cut), (format!("{good}é son \u{fffd}"), true));
    }

    /// Macarcanın `ő` ve `ű` harfleri Batı Avrupa kodlamasında `õ` ve `û` görünür.
    #[test]
    fn hungarian_is_not_taken_for_a_western_language() {
        let hu = "Szerencsés vagy, hogy a véred még a testedben kering.\nKöszönöm.\nMi szél hozott az őrzők földjére?\n";
        assert_eq!(decode(&old(WINDOWS_1250, hu)), (hu.to_owned(), true));
        // Portekizce, Estonca ve Fransızca kendi harfleriyle kalır.
        for text in [
            "Não sei, são paixões e ações.\nVocê é tão bom.\n",
            "Kõik on hästi, ära muretse.\nTänan õhtu eest.\n",
            "C'est sûr, à bientôt, ça va être dû.\n",
        ] {
            assert_eq!(decode(&old(WINDOWS_1252, text)).0, text);
        }
    }

    /// İnternetteki Türkçe altyazılarda en sık görülen iki bozulma.
    #[test]
    fn letters_saved_wrongly_are_repaired() {
        let twice = read(WINDOWS_1252, TR.as_bytes()).into_owned();
        assert!(twice.contains("ÅŸ"), "{twice}");
        let turned = read(WINDOWS_1252, &old(WINDOWS_1254, TR)).into_owned();
        assert!(turned.contains("Þarký"), "{turned}");
        for broken in [twice, turned] {
            assert_eq!(decode(broken.as_bytes()), (TR.to_owned(), true));
        }
        let marked = read(WINDOWS_1252, format!("\u{feff}{TR}").as_bytes()).into_owned();
        assert_eq!(decode(marked.as_bytes()), (TR.to_owned(), true));
    }
}
