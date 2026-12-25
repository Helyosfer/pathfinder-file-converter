//! Symbol, Wingdings, Webdings… tipleriyle yazılmış harflerin Unicode karşılıkları. Bu tiplerde "s"
//! harfi "σ" diye görünür; dosyada yalnız "s" yazar.

use super::style::RunProps;

/// 0x20'den 0xFF'ye, satır başına 16 kod.
type Table = [&'static str; 14];

/// Tabloda karşılığı olmayan ya da hiçbir yazı tipimizde bulunmayan işaret.
const NONE: char = '¿';

/// Adı bir simge tipine ait olan yazı tipinin tablosu.
fn table(font: &str) -> Option<&'static Table> {
    Some(match font.trim().to_lowercase().as_str() {
        "symbol"
        | "symbolmt"
        | "symbol mt"
        | "euclid symbol"
        | "standard symbols l"
        | "standard symbols ps" => &SYMBOL,
        "wingdings 2" | "wingdings2" => &WINGDINGS_2,
        "wingdings 3" | "wingdings3" => &WINGDINGS_3,
        "webdings" => &WEBDINGS,
        "zapfdingbats" | "zapf dingbats" | "itc zapf dingbats" | "monotype sorts" => &DINGBATS,
        f if f.starts_with("wingdings") => &WINGDINGS,
        _ => return None,
    })
}

/// Harfin karşılığı; simge değilse kendisi, karşılığı yoksa `None`.
fn letter(c: char, own: Option<&'static Table>) -> Option<char> {
    let code = match c as u32 {
        x @ 0xF020..=0xF0FF => x - 0xF000,
        // Bölünemez boşluk ve gizli tire simge tipinde de kendisidir.
        0xA0 | 0xAD => return Some(c),
        x @ 0x20..=0xFF if own.is_some() => x,
        _ => return Some(c),
    } as usize
        - 0x20;
    let row = own.unwrap_or(&SYMBOL)[code / 16];
    row.chars().nth(code % 16).filter(|c| *c != NONE)
}

/// Yazıyı Unicode'a çevirir; karşılığı olmayan simge nokta olur ([`lost`]).
pub(crate) fn symbols(t: &str, r: &RunProps) -> (String, RunProps) {
    let own = r.font.as_deref().and_then(table);
    if own.is_none() && !t.contains(|c| ('\u{f000}'..='\u{f0ff}').contains(&c)) {
        return (t.to_owned(), r.clone());
    }
    let out: String = t.chars().map(|c| letter(c, own).unwrap_or('•')).collect();
    let mut r = r.clone();
    if let Some(own) = own {
        // Symbol'ün harfleri Times'ınkilerle aynı kalıptadır; onda olmayanlar DejaVu'dan gelir.
        let serif = std::ptr::eq(own, &SYMBOL) && out.chars().any(|c| c != '•' && c != ' ');
        r.drawn = Some(if serif {
            "Liberation Serif"
        } else {
            "DejaVu Sans"
        });
    }
    (out, r)
}

/// Yazıda karşılığı bilinmeyen bir simge var.
pub(crate) fn lost(t: &str, r: &RunProps) -> bool {
    let own = r.font.as_deref().and_then(table);
    t.chars().any(|c| letter(c, own).is_none())
}

/// Symbol (unicode.org, `VENDORS/ADOBE/symbol.txt`).
const SYMBOL: Table = [
    " !∀#∃%&∋()∗+,−./",
    "0123456789:;<=>?",
    "≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟ",
    "ΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_",
    "‾αβχδεφγηιϕκλμνο",
    "πθρστυϖωξψζ{|}∼¿",
    "¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿",
    "¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿",
    "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓",
    "°±″≥×∝∂•÷≠≡≈…│─↵",
    "ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉",
    "∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓",
    "◊〈®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪",
    "¿〉∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭¿",
];

/// Wingdings.
const WINGDINGS: Table = [
    " ✏✂✁¿¿¿¿☎✆✉✉¿¿¿¿",
    "¿¿¿¿¿¿⌛¿¿¿¿¿¿¿✇✍",
    "✍✌¿¿¿☜☞☝☟¿☺😐☹¿☠⚐",
    "⚑✈☼¿❄✝✞✠✠✡☪☯¿☸♈♉",
    "♊♋♌♍♎♏♐♑♒♓&&●❍■☐",
    "❏❑❒⬧⧫◆❖⬥⌧¿⌘¿¿❝❞¿",
    "⓪①②③④⑤⑥⑦⑧⑨⑩⓿❶❷❸❹",
    "❺❻❼❽❾❿¿¿¿¿¿¿¿¿·•",
    "▪○◉◎◉◎❍▪☐✦✦★✶✴✹✵",
    "¿⌖⟡⌑¿✪✰¿¿¿¿¿¿¿¿¿",
    "¿¿¿←→←→←→←→¿¿❧❧❧",
    "❧❧❧❧❧⌫⌦◀➢▲▼←➲↑↓←",
    "→↑↓↖↗↙↘←➔↑↓↖↗↙↘⇦",
    "⇨⇧⇩⬄⇳⬀⬁⬃⬂▭▫✗✓☒☑¿",
];

/// Wingdings 2.
const WINGDINGS_2: Table = [
    " ✒✒✎✎✄✂☏¿¿¿¿¿¿¿¿",
    "¿¿¿¿¿¿¿¿¿¿¿¿¿¿☜☞",
    "☚☛☜☞☚☛☝☟☝☟☝☟☝☟¿✗",
    "✓☒☑☒☒⊗⊗⦸⦸&&&&‽‽‽",
    "‽¿¿¿¿¿¿¿¿⓪①②③④⑤⑥",
    "⑦⑧⑨⑩⓿❶❷❸❹❺❻❼❽❾❿¿",
    "☉🌕☽☾¿✝✝¿¿¿¿¿¿¿¿¿",
    "¿¿¿¿¿•●⚫⬤○○○○◉⦿◾",
    "■◼⬛⬜□□□▣▣▣▣⬩⬩⬥◆◇",
    "◈◈◈◈◊⬪⬧⧫◊◈◖◗◓◒◼⬥",
    "⬟¿⬣⬢⬢⬢✚✚✚✚✚✚✚✕✕✕",
    "✕✕✕✕✱✱✱✱✱✱✶✶✶✶✶✶",
    "✴✴✴✴✴✦✦✦✦★★✶✶✷✴✹",
    "✹✦✦✯✶✹¿¿※⁂¿¿¿¿¿¿",
];

/// Wingdings 3.
const WINGDINGS_3: Table = [
    " ←→↑↓↖↗↙↘←→↑↓¿¿↑",
    "↓↔↕←→↑↓↯↲↳↰↱↑↑↓↓",
    "↵↳↵↳⇄⇅⇄⇅←→↑↓←→→←",
    "↻↺⎋⌤⌃⌥⎵⍽⇪⇪←→←→←→",
    "←→←→←→←→↑↓↖↗↙↘↔↕",
    "▲▼△▽◄►◁▷◣◢◤◥◀▶▲¿",
    "▼▲▼◀▶◀▶▲▼←→↑↓←→↑",
    "↓←→↑↓←→↑↓←→↑↓←→↑",
    "↓←→↑↓←→←→←→←¿¿¿¿",
    "→←→←→←→↑↓←→↑↓←→↑",
    "↓←→↑↓←→↑↓←→←→←→←",
    "→←→↑↓↖↗↙↘←→↑↓↖↗↙",
    "↘←→↑↓↖↗↙↘←→↑↓←→↑",
    "↓¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿",
];

/// Webdings.
const WEBDINGS: Table = [
    " ¿¿¿☻¿¿¿¿¿¿¿¿¿¿/",
    "−¿¿⏴⏵⏶⏷⏪⏩⏮⏭⏸⏹⏺¿¿",
    "¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿",
    "¿¿¿¿¿¿¿¿¿♥¿¿\\¿¿¿",
    "↻✔¿□¿¿¿■¿ℹ¿¿¿¿⚫¿",
    "¿↻✕?¿¿¿⛳⊘⊖¿¿|¿⚡¿",
    "¿¿¿¿¿¿¿⛷¿¿¿¿¿¿¿¿",
    "¿¿¿¿¿¿¿¿✯✉✉✉✎¿¿¿",
    "¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿♫",
    "¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿",
    "¿¿¿¿¿☎¿¿¿¿¿¿¿¿¿¿",
    "¿¿¿¿¿☀☁☁☂☁☂❄⚡¿¿¿",
    "☾¿¿¿¿¿¿¿Ⓟ♿△¿¿¿¿¿",
    "¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿",
];

/// ITC Zapf Dingbats (`VENDORS/ADOBE/zdingbat.txt`).
const DINGBATS: Table = [
    " ✁✂✃✄☎✆✇✈✉☛☞✌✍✎✏",
    "✐✑✒✓✔✕✖✗✘✙✚✛✜✝✞✟",
    "✠✡✢✣✤✥✦✧★✩✪✫✬✭✮✯",
    "✰✱✲✳✴✵✶✷✸✹✺✻✼✽✾✿",
    "❀❁❂❃❄❅❆❇❈❉❊❋●❍■❏",
    "❐❑❒▲▼◆❖◗❘❙❚❛❜❝❞¿",
    "¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿",
    "¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿¿",
    "¿❡❢❣❤❥❦❧♣♦♥♠①②③④",
    "⑤⑥⑦⑧⑨⑩❶❷❸❹❺❻❼❽❾❿",
    "➀➁➂➃➄➅➆➇➈➉➊➋➌➍➎➏",
    "➐➑➒➓➔→↔↕➘➙➚➛➜➝➞➟",
    "➠➡➢➣➤➥➦➧➨➩➪➫➬➭➮➯",
    "¿➱➲➳➴➵➶➷➸➹➺➻➼➽➾¿",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn read(font: &str, t: &str) -> String {
        let r = RunProps {
            font: Some(font.to_owned()),
            ..Default::default()
        };
        symbols(t, &r).0
    }

    #[test]
    fn tables_are_complete() {
        for t in [
            &SYMBOL,
            &WINGDINGS,
            &WINGDINGS_2,
            &WINGDINGS_3,
            &WEBDINGS,
            &DINGBATS,
        ] {
            assert!(t.iter().all(|r| r.chars().count() == 16));
        }
    }

    #[test]
    fn symbol_letters_are_greek() {
        assert_eq!(
            read("Symbol", "abgdezhqiklmnxoprstufcyw"),
            "αβγδεζηθικλμνξοπρστυφχψω"
        );
        assert_eq!(
            read("Symbol", "ABGDEZHQIKLMNXOPRSTUFCYW"),
            "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩ"
        );
        assert_eq!(read("Symbol", "s = 5, l \u{a3} 3"), "σ = 5, λ ≤ 3");
        // `w:sym` harfleri özel alandadır; simge tipi olmayan yazıda da Symbol sayılırlar.
        assert_eq!(read("Times New Roman", "s\u{f073}\u{f0b7}"), "sσ•");
        // Zaten Unicode yazılmış harf ve bölünemez boşluk olduğu gibi kalır.
        assert_eq!(read("Symbol", "σ\u{a0}\u{ad}"), "σ\u{a0}\u{ad}");
    }

    #[test]
    fn each_dingbat_font_has_its_own_table() {
        assert_eq!(read("Wingdings", "\u{f0fc}\u{f0a7}\u{f0d8}v"), "✓▪➢❖");
        assert_eq!(read("Wingdings 2", "\u{f052}P"), "☑✓");
        assert_eq!(read("Wingdings 3", "\u{f022}"), "→");
        assert_eq!(read("ZapfDingbats", "4"), "✔");
    }

    #[test]
    fn unknown_symbols_are_told() {
        let r = |font: &str| RunProps {
            font: Some(font.to_owned()),
            ..Default::default()
        };
        // Bomba: Unicode'da var, yazı tiplerimizde yok.
        assert!(lost("M", &r("Wingdings")) && read("Wingdings", "M") == "•");
        assert!(!lost("M", &r("Symbol")) && !lost("M", &r("Arial")));
    }
}
