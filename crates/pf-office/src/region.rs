//! Bilgisayarın bölge ayarı: Excel'in dosyaya yazmayıp işletim sisteminden okuduğu tarih sırası,
//! ayırıcılar, para birimi ve kâğıt. Değerler Windows'unkilerdir (`table.rs`).

mod table;

use table::REGIONS;

/// Sayı ve tarihlerin yazılışı. Excel bunu dosyaya değil bilgisayarın bölge ayarına yazar; bu
/// yüzden çağıran söyler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Locale {
    /// Amerika.
    #[default]
    En,
    Tr,
    Other(&'static Region),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Region {
    /// Windows'un adı: `de-DE`, `sr-Latn-RS`.
    pub(crate) name: &'static str,
    /// Windows'un numarası (`LCID`); yeni bölgelerin yoktur (0).
    pub(crate) lcid: u32,
    /// Ay ve gün adlarının `numfmt::names`teki anahtarı.
    pub(crate) names: u32,
    /// Ondalık ve binlik.
    pub(crate) marks: (char, char),
    /// Liste ayırıcısı: CSV alanları, grafik etiketleri.
    pub(crate) list: char,
    /// Biçimde `/` yazan yere konan tarih ayırıcısı.
    pub(crate) date: char,
    /// Kısa ve uzun tarih, saat: Excel biçimi olarak.
    pub(crate) short: &'static str,
    pub(crate) long: &'static str,
    pub(crate) time: &'static str,
    /// Para simgesi, artı ve eksi tutarın Windows'taki sıra numarası (`LOCALE_ICURRENCY`,
    /// `LOCALE_INEGCURR`).
    pub(crate) currency: (&'static str, usize, usize),
    /// Öğleden önce ve sonra.
    pub(crate) halves: (&'static str, &'static str),
    /// Yazıcı kâğıdı ABD Letter (Kuzey ve Orta Amerika'nın çoğu); ötekilerde A4.
    pub(crate) letter: bool,
    /// Binlikten sonrası ikişer ayrılır (Hindistan: 12,34,567).
    pub(crate) lakh: bool,
}

impl Locale {
    /// `name`: Windows'un (`de-DE`, `sr-Latn-RS`) ya da Linux'un (`de_DE.UTF-8`, `sr_RS@latin`) bölge adı.
    pub fn named(name: &str) -> Locale {
        let (name, variant) = name.split_once('@').unwrap_or((name, ""));
        let name = name.split('.').next().unwrap_or("").replace('_', "-");
        let mut parts = name.split('-');
        let lang = parts.next().unwrap_or("").to_lowercase();
        let country = parts.next_back().unwrap_or("");
        let lang = match (lang.as_str(), country) {
            ("" | "c" | "posix", _) | ("en", "") => return Locale::En,
            ("en", c) if c.eq_ignore_ascii_case("us") => return Locale::En,
            ("tr", _) => return Locale::Tr,
            // Linux'un Norveççesi.
            ("no", _) => "nb",
            (l, _) => l,
        };
        let same = |r: &&Region| r.name.split('-').next() == Some(lang);
        let there = |r: &&Region| {
            let own = r.name.rsplit('-').next();
            same(r) && own.is_some_and(|c| c.eq_ignore_ascii_case(country))
        };
        let latin = |r: &&Region| there(r) && r.name.contains("-Latn-");
        let exact = |r: &&Region| r.name.eq_ignore_ascii_case(&name);
        let find = |hit: &dyn Fn(&&Region) -> bool| REGIONS.iter().find(hit);
        // Her dilin ilk satırı ana bölgesidir; ilk dil uluslararası İngilizcedir.
        find(&exact)
            .or_else(|| find(&latin).filter(|_| variant == "latin"))
            .or_else(|| find(&there))
            .or_else(|| find(&same))
            .or(REGIONS.first())
            .map_or(Locale::En, Locale::Other)
    }

    /// Belgede yazan dillerden (`de-DE`) belgeninki: İngilizce olmayan ilki, yoksa ilki.
    pub(crate) fn of_document<'a>(langs: impl Iterator<Item = &'a str>) -> Locale {
        // `x-none`: yazım denetimi kapalı.
        let mut langs = langs
            .filter(|l| !matches!(*l, "" | "x-none" | "zxx"))
            .map(Locale::named);
        let english = |l: &Locale| match l {
            Locale::En => true,
            Locale::Tr => false,
            Locale::Other(r) => r.name.starts_with("en-"),
        };
        let first = langs.next().unwrap_or_default();
        if english(&first) {
            langs.find(|l| !english(l)).unwrap_or(first)
        } else {
            first
        }
    }

    /// Kâğıdı yazılmamış belge ABD Letter'a mı basılır.
    pub(crate) fn letter(self) -> bool {
        match self {
            Locale::En => true,
            Locale::Tr => false,
            Locale::Other(r) => r.letter,
        }
    }
}

/// Uzak Doğu'nun ve Tayland'ın kendi numaraları başka bölgede bunlar gibi görünür (SheetJS'in Excel
/// 2019 ölçümü).
pub(crate) fn known_elsewhere(id: u32) -> u32 {
    match id {
        27..=31 | 50..=58 | 71 => 14,
        59..=62 | 67 | 68 | 72..=75 => id - 58,
        69 | 70 => id - 57,
        76..=78 => id - 56,
        79..=81 => id - 34,
        _ => id,
    }
}

impl Region {
    /// Biçimde yazan dil numarasının (`[$-41A]`) ay ve gün adları.
    pub(crate) fn names_of(lcid: u32) -> Option<u32> {
        // Excel burada bölgenin bugünkü adlarını değil eski Windows'unkileri basar: Yeni Zelanda "Sept" yazar,
        // `[$-1409]` ise "Sep". Çekya, Norveç, Polonya ve İspanya'nınkiler `names.rs`tedir.
        if lcid & 0x3FF == 0x09 || matches!(lcid, 0x0405 | 0x0414 | 0x0415 | 0x0C0A) {
            return Some(lcid & 0x3FF);
        }
        // Sırbistan-Karadağ'dan kalma numaralar.
        let lcid = match lcid {
            0x081A => 0x241A,
            0x0C1A => 0x281A,
            n => n,
        };
        let r = REGIONS.iter().find(|r| r.lcid == lcid && lcid > 0)?;
        Some(r.names)
    }

    pub(crate) fn language(&self) -> &str {
        self.name.split('-').next().unwrap_or("")
    }

    /// Basitleştirilmiş Çince mi.
    pub(crate) fn simplified(&self) -> bool {
        matches!(self.name, "zh-CN" | "zh-SG" | "zh-Hans-HK" | "zh-Hans-MO")
    }

    /// Japonya, Çin, Tayvan ve Kore'nin kendi biçim numaraları (ECMA-376 18.8.30).
    fn asian(&self, id: u32) -> Option<&'static str> {
        let old = self.simplified();
        // Sonraki numaralar öncekileri yineler.
        let id = match id {
            29 | 51 | 54 | 58 => 28,
            36 | 50 | 57 => 27,
            52 if old => 27,
            53 if old => 28,
            52 | 55 => 34,
            53 | 56 => 35,
            27..=35 => id,
            _ => return None,
        };
        let [d27, d28, d30, d31, t32, t33, d34, d35] = match self.language() {
            "ja" => [
                "[$-411]ge.m.d",
                "[$-411]ggge\"年\"m\"月\"d\"日\"",
                "m/d/yy",
                "yyyy\"年\"m\"月\"d\"日\"",
                "h\"時\"mm\"分\"",
                "h\"時\"mm\"分\"ss\"秒\"",
                "yyyy\"年\"m\"月\"",
                "m\"月\"d\"日\"",
            ],
            "ko" => [
                "yyyy\"年\" mm\"月\" dd\"日\"",
                "mm-dd",
                "mm-dd-yy",
                "yyyy\"년\" mm\"월\" dd\"일\"",
                "h\"시\" mm\"분\"",
                "h\"시\" mm\"분\" ss\"초\"",
                "yyyy-mm-dd",
                "yyyy-mm-dd",
            ],
            "zh" if old => [
                "yyyy\"年\"m\"月\"",
                "m\"月\"d\"日\"",
                "m-d-yy",
                "yyyy\"年\"m\"月\"d\"日\"",
                "h\"时\"mm\"分\"",
                "h\"时\"mm\"分\"ss\"秒\"",
                "AM/PMh\"时\"mm\"分\"",
                "AM/PMh\"时\"mm\"分\"ss\"秒\"",
            ],
            "zh" => [
                "[$-404]e/m/d",
                "[$-404]e\"年\"m\"月\"d\"日\"",
                "m/d/yy",
                "yyyy\"年\"m\"月\"d\"日\"",
                "hh\"時\"mm\"分\"",
                "hh\"時\"mm\"分\"ss\"秒\"",
                "AM/PMhh\"時\"mm\"分\"",
                "AM/PMhh\"時\"mm\"分\"ss\"秒\"",
            ],
            _ => return None,
        };
        let codes = [d27, d28, d28, d30, d31, t32, t33, d34, d35];
        codes.get(id as usize - 27).copied()
    }

    /// `id` numaralı yerleşik Excel biçiminin bu bölgedeki yazılışı; her yerde aynıysa `None`.
    pub(crate) fn code(&self, id: u32) -> Option<String> {
        if let Some(code) = self.asian(id) {
            return Some(code.into());
        }
        let id = known_elsewhere(id);
        let day = if self.short.contains("dd") { "dd" } else { "d" };
        // Günle ay ve ayla yıl arası (`04. Jan 27`) Windows'ta yazmaz, Excel'in kendi kalıbıdır.
        let (first, then) = match self.name {
            "de-DE" | "de-CH" | "de-LI" => (". ", " "),
            "pt-BR" | "nl-BE" => ("/", "/"),
            _ if self.date == '.' => (".", "."),
            _ => ("-", "-"),
        };
        let hour = if self.time.contains("hh") { "hh" } else { "h" };
        let colon = if self.time.contains("h.") { "." } else { ":" };
        let number = |id: u32| {
            if id % 4 == 1 || id % 4 == 2 {
                "#,##0"
            } else {
                "#,##0.00"
            }
        };
        Some(match id {
            5..=8 => self.money(number(id), true, id.is_multiple_of(2)),
            9 | 10 if self.name.ends_with("-FI") => ["0 %", "0.00 %"][id as usize - 9].into(),
            14 => self.short.into(),
            15 => format!("{day}{first}mmm{then}yy"),
            16 => format!("{day}{first}mmm"),
            17 => format!("mmm{then}yy"),
            20 => format!("{hour}{colon}mm"),
            21 => format!("{hour}{colon}mm{colon}ss"),
            22 => format!("{} {hour}{colon}mm", self.short),
            37..=40 => self.money(number(id), false, id.is_multiple_of(2)),
            41..=44 => self.account(
                ["#,##0", "#,##0.00"][(id as usize - 41) / 2],
                id.is_multiple_of(2),
            ),
            _ => return None,
        })
    }

    /// Saat ve dakika (üst bilgideki `&T`).
    pub(crate) fn clock(&self) -> String {
        self.time.replace(":ss", "").replace(".ss", "")
    }

    /// Simge sayıdan sonra mı gelir.
    fn trails(&self) -> bool {
        self.currency.1 % 2 == 1
    }

    /// Yazılacak simge. Simgesiz tutarda sayının ardındakinin yeri boş kalır, öndeki hiç yoktur.
    fn symbol(&self, shown: bool) -> String {
        let s = self.currency.0;
        match (shown, self.trails()) {
            (true, _) => format!("\"{s}\""),
            (false, true) => s.chars().flat_map(|c| ['_', c]).collect(),
            (false, false) => String::new(),
        }
    }

    /// Artı ve eksi tutar. Kalıplar Windows'un numaralarındaki sıradadır: `n` sayı, `$` simge.
    fn money(&self, number: &str, shown: bool, red: bool) -> String {
        const PLUS: [&str; 4] = ["$n", "n$", "$ n", "n $"];
        const MINUS: [&str; 16] = [
            "($n)", "-$n", "$-n", "$n-", "(n$)", "-n$", "n-$", "n$-", "-n $", "-$ n", "n $-",
            "$ n-", "$ -n", "n- $", "($ n)", "(n $)",
        ];
        let symbol = self.symbol(shown);
        let fill = |pattern: &str| {
            let pattern = match symbol.is_empty() {
                true => pattern.replace(' ', ""),
                false => pattern.to_owned(),
            };
            pattern
                .replace('n', "\0")
                .replace('$', &symbol)
                .replace('\0', number)
        };
        let minus = MINUS[self.currency.2];
        // Eksi tutarın sonundaki işaretin yeri artıda boş kalır; basamaklar alt alta gelir.
        let room = match minus.chars().last() {
            Some(')') => "_)",
            Some('-') => "_-",
            _ => "",
        };
        let red = if red { "[Red]" } else { "" };
        format!("{}{room};{red}{}", fill(PLUS[self.currency.1]), fill(minus))
    }

    /// Muhasebe biçimi: simge ve sayı hücrenin iki ucunda. Eksi, para biçimindeki yerindedir: ayraç, sayının
    /// önü, en baş ya da son.
    fn account(&self, number: &str, shown: bool) -> String {
        let symbol = self.symbol(shown);
        let (before, after) = match self.trails() {
            true => (String::new(), format!(" {symbol}")),
            false => (symbol, String::new()),
        };
        let dash = if number.contains('.') {
            "\"-\"??"
        } else {
            "\"-\""
        };
        let (b, n, a) = (before, number, after);
        match self.currency.2 {
            0 | 4 | 14 | 15 => {
                format!("_({b}* {n}_){a};_({b}* ({n}){a};_({b}* {dash}_){a};_(@_)")
            }
            2 | 12 => format!("_ {b}* {n}{a}_ ;_ {b}* -{n}{a}_ ;_ {b}* {dash}{a}_ ;_ @_ "),
            1 | 5 | 8 | 9 => {
                format!("_-{b}* {n}{a}_-;-{b}* {n}{a}_-;_-{b}* {dash}{a}_-;_-@_-")
            }
            _ => format!("_-{b}* {n}{a}_-;_-{b}* {n}{a}-;_-{b}* {dash}{a}_-;_-@_-"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str) -> &'static str {
        match Locale::named(name) {
            Locale::En => "en-US",
            Locale::Tr => "tr-TR",
            Locale::Other(r) => r.name,
        }
    }

    #[test]
    fn regions_are_found_by_windows_and_linux_names() {
        for (name, region) in [
            ("tr-TR", "tr-TR"),
            ("tr_TR.UTF-8", "tr-TR"),
            ("tr", "tr-TR"),
            ("tr_CY@euro", "tr-TR"),
            ("en-US", "en-US"),
            ("en_US.UTF-8", "en-US"),
            // Ayarsız Linux.
            ("", "en-US"),
            ("C", "en-US"),
            ("C.UTF-8", "en-US"),
            ("POSIX", "en-US"),
            ("de-DE", "de-DE"),
            ("de_DE.UTF-8", "de-DE"),
            ("de_CH@euro", "de-CH"),
            ("DE-de", "de-DE"),
            ("en_GB.UTF-8", "en-GB"),
            ("sr-Latn-RS", "sr-Latn-RS"),
            ("sr_RS.UTF-8", "sr-Cyrl-RS"),
            ("sr_RS.UTF-8@latin", "sr-Latn-RS"),
            ("sr_RS@latin", "sr-Latn-RS"),
            ("zh-Hant-TW", "zh-TW"),
            ("zh_CN.GB18030", "zh-CN"),
            ("no_NO", "nb-NO"),
            // Tabloda olmayan ülkede dilin ana bölgesi; İngilizcede uluslararası olan.
            ("de-XX", "de-DE"),
            ("en-TR", "en-001"),
            ("pt", "pt-BR"),
            ("en", "en-US"),
            // Tanınmayan dil: Amerika'nın yazılışı yalnız Amerika'nındır.
            ("trv-TW", "en-001"),
            ("xx", "en-001"),
        ] {
            assert_eq!(found(name), region, "{name:?}");
        }
    }

    #[test]
    fn the_table_is_sound() {
        assert!(REGIONS.len() > 300);
        for (i, r) in REGIONS.iter().enumerate() {
            assert!(REGIONS[..i].iter().all(|o| o.name != r.name), "{}", r.name);
            assert_eq!(found(r.name), r.name);
            assert_ne!(r.marks.0, r.marks.1, "{}", r.name);
            assert!(matches!(r.marks.0, '.' | ','), "{}", r.name);
            assert!(r.currency.1 < 4 && r.currency.2 < 16 && !r.currency.0.is_empty());
            let has = |code: &str, parts: &[&str]| parts.iter().all(|p| code.contains(p));
            assert!(has(r.short, &["d", "m", "y"]), "{}: {}", r.name, r.short);
            // Çince, Japonca ve Korecede ay sayıyla yazılır (`2027年1月4日`).
            assert!(has(r.long, &["d", "m", "yy"]), "{}: {}", r.name, r.long);
            assert!(has(r.time, &["h", "mm", "ss"]), "{}: {}", r.name, r.time);
        }
    }

    #[test]
    fn a_document_has_one_language() {
        for (langs, want) in [
            (&[][..], "en-US"),
            (&["en-US"], "en-US"),
            (&["en-GB", "en-US"], "en-GB"),
            (&["tr-TR"], "tr-TR"),
            // İngilizce denetimi açık kalmış parçalar belgenin dilini değiştirmez.
            (&["en-US", "de-DE", "en-US", "fr-FR"], "de-DE"),
            // "Denetleme yapma" bir dil değildir.
            (&["x-none", "zxx", "", "pt-BR"], "pt-BR"),
            (&["x-none"], "en-US"),
        ] {
            let l = Locale::of_document(langs.iter().copied());
            let name = match l {
                Locale::Other(r) => r.name,
                l => found(if l == Locale::Tr { "tr" } else { "en" }),
            };
            assert_eq!(name, want, "{langs:?}");
        }
    }

    #[test]
    fn letter_paper_is_american() {
        let letter = |n: &str| matches!(Locale::named(n), Locale::Other(r) if r.letter);
        for n in ["en-CA", "fr-CA", "es-MX", "es-CL", "es-CO", "en-PH"] {
            assert!(letter(n), "{n}");
        }
        for n in [
            "en-GB", "de-DE", "es-ES", "es-AR", "pt-BR", "ja-JP", "en-AU",
        ] {
            assert!(!letter(n), "{n}");
        }
    }
}
