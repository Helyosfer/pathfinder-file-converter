//! Simge yazı tipleri (Symbol, Wingdings, Webdings) → Unicode. Bu yazı tipleri programla gelmez;
//! harfler, gömülü DejaVu Sans'ta bulunan en yakın karşılıklarıyla yazılır.

/// 0x20–0xFF, sırayla. `·` karşılığı olmayan yerdir; madde imi olur.
const WINGDINGS: &str = " ✎✂✁····✆✆✉✉···········⌨······✇✍✎✌···☜☞☝☟·☺☺☹✹☠⚐⚐✈☼·❄✝✞✞✠✡☪☯·☸♈♉♊♋♌♍♎♏♐♑♒♓&&●❍■□□❑❒◆◆◆❖◆☒☑⌘❀✿❝❞·○①②③④⑤⑥⑦⑧⑨⑩●❶❷❸❹❺❻❼❽❾❿❧❧❧❧❧❧❧❧••▪○◯◯◉◎○▪◻▲✦★✶✴✹✵✛✛◇◇·✪✰◷◷◷◷◷◷◷◷◷◷◷◷↙↘↖↗↲↳↰↱❧❧❧❧❧❧❧❧❧❧⌫⌦◀➢▲▼⬅➲⬆⬇←→↑↓↖↗↙↘⬅➔⬆⬇⬉⬈⬋⬊⇦⇨⇧⇩⬄⇳⇖⇗⇙⇘▭▫✗✓☒☑⊞";
const WINGDINGS2: &str = " ✎✎✎✎✂✂✆✆··············⌨·········☜☞☜☞☝☟········✗✓☒☑☒☒⊗⊗⊘⊘&&&&?&&&········○①②③④⑤⑥⑦⑧⑨⑩●❶❷❸❹❺❻❼❽❾❿·☉○☽☾·✝✝◷◷◷◷◷◷◷◷◷◷◷◷❧❧∙••●●○◯◉⊙◉▪▪▪■□□□□□▣▣▣▣▣◆◆◇◇◈◈◈◈◈◆◆◊◊◖◗◐◑■◆⬟▲⬣⬢⬢⬢✚✚✚✚✚✚✚✖✖✖✖✖✖✖✶✶✶✶✶✶✶✶✶✶✹✹✹✹✹✹✹✹✦✦★★✦★✶✶✹✷✸✹★✦✯✶✹✹✹※⁂·····";
const WINGDINGS3: &str = " ←→↑↓↖↗↙↘⇤⇥↥↧↚↛↥↧↔↕↫↬↥↧↯↲↳↰↱↵↴↶↷↶↷↶↷⇄⇅⇤⇥⇇⇉⇈⇊↶↷↶↷↻↺·⌤⌃⌥··⇪·←→↑↓↖↗↙↘←→↑↓←→↑↓↖↗↙↘↔↕▲▼△▽◀▶◁▷◣◢◤◥◂▸▴·▾▾▲▼◀▶◂▸▴▾◀▶▲▼➤➤➤➤⬅➡⬆⬇⬉⬈⬋⬊←→↑↓↖↗↙↘←→↑↓↖↗↙↘↔↕←→↑↓↖↗↙↘⬅➡⬆⬇⬉⬈⬋⬊⇦⇨⇧⇩⇖⇗⇙⇘⇠⇢⇡⇣························································";
const WEBDINGS: &str = " ················▭▭◀▶▲▼«»◂▸‖■●··✎✎✎☆☆··▬▬▬☎☎✉············♥·☯·☸···✔☂□✔?▭■♿i⊘⊘♥♠●●⚐♣✕▬⊙♦◊◐◒◯⊘···♪··························★★····················♫♪···············································································";
const SYMBOL: &str = " !∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼·································€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…|―↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊⟨®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪·⟩∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭·";

/// Simge yazı tipiyse tablosu.
fn table(font: &str) -> Option<&'static str> {
    let f = font.trim().to_lowercase();
    Some(match f.as_str() {
        "wingdings" => WINGDINGS,
        "wingdings 2" => WINGDINGS2,
        "wingdings 3" => WINGDINGS3,
        "webdings" => WEBDINGS,
        "symbol" => SYMBOL,
        _ => return None,
    })
}

pub(crate) fn is_symbol_font(font: &str) -> bool {
    table(font).is_some()
}

/// Harfin simge yazı tipindeki numarası.
fn code(font: &str, c: char) -> Option<u32> {
    match c as u32 {
        x @ 0xF020..=0xF0FF => Some(x - 0xF000),
        x @ 0x20..=0xFF => Some(x),
        // Bazı programlar 0x80–0x9F arasını Windows harfleriyle yazar.
        x => "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ"
            .chars()
            .position(|w| w as u32 == x)
            .filter(|_| is_symbol_font(font))
            .map(|i| 0x80 + i as u32),
    }
}

/// Sık kullanılan imlerin asıl kutusuna oturması için: boy oranı, sağa ve yukarı kayma, sondaki
/// boşluk (boyun katı). Kutular PowerPoint'in PDF'lerindeki yazı tiplerinden ölçüldü.
const FITS: &[(&str, u32, [f64; 4])] = &[
    ("wingdings", 0x6C, [0.758, 0.043, 0.165, 0.043]),
    ("wingdings", 0x6E, [0.757, 0.016, 0.164, 0.016]),
    ("wingdings", 0x6F, [0.757, 0.016, 0.164, 0.016]),
    ("wingdings", 0xA8, [0.890, 0.004, 0.130, 0.004]),
    ("wingdings", 0xA7, [0.582, 0.032, 0.210, 0.032]),
    ("wingdings", 0xD8, [1.062, -0.081, 0.029, -0.015]),
    ("wingdings", 0xFC, [1.257, -0.103, -0.012, -0.164]),
    ("wingdings", 0x71, [0.930, 0.029, 0.045, 0.029]),
    ("wingdings", 0x75, [1.070, 0.082, 0.084, 0.082]),
    ("wingdings", 0xE0, [1.276, -0.050, -0.038, -0.040]),
    ("wingdings", 0xFE, [1.065, -0.004, -0.007, -0.058]),
    ("wingdings 2", 0xA1, [0.777, 0.014, 0.159, 0.014]),
    ("wingdings 3", 0x75, [1.016, 0.055, 0.097, 0.043]),
    ("symbol", 0xB7, [1.243, -0.137, -0.173, -0.137]),
];

pub(crate) fn fit(font: &str, c: char) -> Option<[f64; 4]> {
    let (font, code) = (font.trim().to_lowercase(), code(font, c)?);
    let hit = FITS.iter().find(|f| f.0 == font && f.1 == code)?;
    Some(hit.2)
}

/// Simge yazı tipindeki harfin Unicode karşılığı. Özel alandaki (U+F0xx) harfler başka yazı
/// tiplerinde de çevrilir.
pub(crate) fn letter(font: &str, c: char) -> char {
    let Some(code) = code(font, c) else {
        return c;
    };
    let Some(t) = table(font) else {
        // Yazı tipi söylenmemiş özel harf: Office bunları çoğunlukla Symbol'den alır.
        return if c as u32 >= 0xF000 {
            pick(SYMBOL, code)
        } else {
            c
        };
    };
    pick(t, code)
}

fn pick(table: &str, code: u32) -> char {
    match table.chars().nth(code as usize - 0x20) {
        Some('·') | None => '•',
        Some(c) => c,
    }
}

/// Matematik alfabesinin harfi (𝑎, 𝐁, 𝟏) → sade harf. Gömülü yazı tiplerinde bu alfabe yoktur.
pub(crate) fn plain(c: char) -> char {
    let code = c as u32;
    let of = |base: u32, i: u32| char::from_u32(base + i).unwrap_or(c);
    match code {
        0x210E => 'h',
        0x1D400..=0x1D6A3 => match (code - 0x1D400) % 52 {
            i @ 0..=25 => of(0x41, i),
            i => of(0x61, i - 26),
        },
        0x1D6A4 => 'ı',
        0x1D6A5 => 'ȷ',
        0x1D6A8..=0x1D7CB => match (code - 0x1D6A8) % 58 {
            17 => 'Θ',
            i @ 0..=24 => of(0x391, i),
            25 => '∇',
            i @ 26..=50 => of(0x3B1, i - 26),
            51 => '∂',
            52 => 'ε',
            53 => 'θ',
            54 => 'κ',
            55 => 'φ',
            56 => 'ρ',
            _ => 'π',
        },
        0x1D7CE..=0x1D7FF => of(0x30, (code - 0x1D7CE) % 10),
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_letters_become_plain() {
        let all: String = "𝑎𝐁𝒛𝓐𝔷𝕏𝟏𝟿𝛂𝝎𝜴ℎ𝚤x".chars().map(plain).collect();
        assert_eq!(all, "aBzAzX19αωΩhıx");
    }
    use crate::Fonts;

    #[test]
    fn the_usual_bullets_are_right() {
        for (font, code, want) in [
            ("Wingdings", '§', '▪'),
            ("Wingdings", 'Ø', '➢'),
            ("Wingdings", 'ü', '✓'),
            ("Wingdings", 'q', '❑'),
            ("Wingdings", 'v', '❖'),
            ("Wingdings", 'n', '■'),
            ("Wingdings", 'l', '●'),
            ("Wingdings", 'à', '→'),
            ("Wingdings", 'J', '☺'),
            ("Wingdings", '\u{f0fe}', '☑'),
            ("Wingdings 2", 'P', '✓'),
            ("Wingdings 2", '\u{f098}', '●'),
            ("Wingdings 2", '\u{f0a2}', '■'),
            ("Wingdings 3", '\u{f075}', '▶'),
            ("Wingdings 3", '}', '▸'),
            ("Webdings", '4', '▶'),
            ("Webdings", 'a', '✔'),
            ("Symbol", '·', '•'),
            ("Symbol", '\u{f061}', 'α'),
            ("Symbol", 'W', 'Ω'),
            ("Symbol", '®', '→'),
            ("Symbol", '³', '≥'),
            ("Arial", '\u{f0b7}', '•'),
            ("Arial", 'q', 'q'),
        ] {
            assert_eq!(letter(font, code), want, "{font} {code:?}");
        }
    }

    #[test]
    fn every_symbol_is_in_the_bundled_font() {
        let fonts = Fonts::bundled();
        for (name, t) in [
            ("Wingdings", WINGDINGS),
            ("Wingdings 2", WINGDINGS2),
            ("Wingdings 3", WINGDINGS3),
            ("Webdings", WEBDINGS),
            ("Symbol", SYMBOL),
        ] {
            assert_eq!(t.chars().count(), 0xE0, "{name}");
            for c in t.chars() {
                assert!(fonts.covers(c), "{name}: {c:?} yazı tipinde yok");
            }
        }
    }
}
