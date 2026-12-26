//! Excel sayı biçimleri (`#,##0.00`, `dd.mm.yyyy`, `0%` …).
//!
//! ECMA-376'nın söylemediği yerde kurallar gerçek Excel'in yayımlanmış sonuçlarındandır (SheetJS,
//! Apache POI ve ExcelNumberFormat'ın sınama tabloları).

mod names;

use std::borrow::Cow;

use crate::region::known_elsewhere;
use crate::Locale;
pub(crate) use names::date_word;
use names::Lang;

/// Biçimin yazı rengi.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Ink {
    Rgb(&'static str),
    /// `[Color1]`–`[Color56]`: çalışma kitabının renk tablosundaki sırası.
    Numbered(usize),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Shown {
    pub text: String,
    /// `[Red]` gibi biçim rengi.
    pub color: Option<Ink>,
    /// `*x`: hücreyi dolduracak kadar yinelenen karakter ve yazıdaki yeri (bayt).
    pub fill: Option<(usize, char)>,
    /// "Genel" biçim: sığmazsa basamakları azaltılabilir.
    pub general: bool,
    /// "Metin" (`@`) biçimi.
    pub as_text: bool,
}

/// `*x` işareti. XML'de bulunamayan bir karakterdir, belgedeki yazıyla karışmaz.
const FILL: char = '\u{FFFE}';

fn shown(text: String, sec: &Section) -> Shown {
    let mut s = Shown {
        color: sec.color,
        general: sec.toks.contains(&Tok::General),
        as_text: sec.toks.contains(&Tok::Text),
        ..Default::default()
    };
    if let Some(at) = text.find(FILL) {
        s.fill = text[at..].chars().nth(1).map(|c| (at, c));
    }
    // Biçimde birden çok `*` varsa ilki geçerlidir.
    let mut skip = false;
    s.text = text
        .chars()
        .filter(|c| {
            let drop = skip || *c == FILL;
            skip = *c == FILL;
            !drop
        })
        .collect();
    s
}

struct Marks {
    decimal: char,
    group: Group,
}

/// Binlik ayırıcı.
#[derive(Clone, Copy)]
struct Group {
    mark: char,
    /// Binlikten sonrası ikişer ayrılır (12,34,567).
    lakh: bool,
}

impl Group {
    /// Sağdan `placed` basamak yazıldıktan sonra ayırıcı gelir mi.
    fn cuts(self, placed: usize) -> bool {
        match self.lakh {
            true => placed >= 3 && placed % 2 == 1,
            false => placed > 0 && placed.is_multiple_of(3),
        }
    }
}

fn marks(l: Locale) -> Marks {
    let ((decimal, mark), lakh) = match l {
        Locale::En => (('.', ','), false),
        Locale::Tr => ((',', '.'), false),
        Locale::Other(r) => (r.marks, r.lakh),
    };
    Marks {
        decimal,
        group: Group { mark, lakh },
    }
}

/// Yerleşik biçim numaraları (ECMA-376 18.8.30). Tarih ve para birimi bölgeye göre değişir; dosya
/// tanımlarını yazmadıysa Excel bilgisayarınkini kullanır.
pub(crate) fn builtin(id: u32, l: Locale) -> Cow<'static, str> {
    let plain = |tr| fixed_builtin(known_elsewhere(id), tr).into();
    match l {
        Locale::Other(r) => r.code(id).map_or_else(|| plain(false), Cow::from),
        _ => plain(l == Locale::Tr),
    }
}

fn fixed_builtin(id: u32, tr: bool) -> &'static str {
    let own = |en: &'static str, own: &'static str| if tr { own } else { en };
    match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 => own("$#,##0_);($#,##0)", "₺#,##0;-₺#,##0"),
        6 => own("$#,##0_);[Red]($#,##0)", "₺#,##0;[Red]-₺#,##0"),
        7 => own("$#,##0.00_);($#,##0.00)", "₺#,##0.00;-₺#,##0.00"),
        8 => own("$#,##0.00_);[Red]($#,##0.00)", "₺#,##0.00;[Red]-₺#,##0.00"),
        9 => own("0%", "%0"),
        10 => own("0.00%", "%0.00"),
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => own("m/d/yyyy", "d/mm/yyyy"),
        15 => own("d-mmm-yy", "dd/mmm/yy"),
        16 => own("d-mmm", "dd/mmm"),
        17 => own("mmm-yy", "mmm/yy"),
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => own("h:mm", "hh:mm"),
        21 => own("h:mm:ss", "hh:mm:ss"),
        22 => own("m/d/yyyy h:mm", "d/mm/yyyy hh:mm"),
        37 => own("#,##0_);(#,##0)", "#,##0;-#,##0"),
        38 => own("#,##0_);[Red](#,##0)", "#,##0;[Red]-#,##0"),
        39 => own("#,##0.00_);(#,##0.00)", "#,##0.00;-#,##0.00"),
        40 => own("#,##0.00_);[Red](#,##0.00)", "#,##0.00;[Red]-#,##0.00"),
        41 => own(
            "_(* #,##0_);_(* (#,##0);_(* \"-\"_);_(@_)",
            "_-* #,##0_-;-* #,##0_-;_-* \"-\"_-;_-@_-",
        ),
        42 => own(
            "_($* #,##0_);_($* (#,##0);_($* \"-\"_);_(@_)",
            "_-₺* #,##0_-;-₺* #,##0_-;_-₺* \"-\"_-;_-@_-",
        ),
        43 => own(
            "_(* #,##0.00_);_(* (#,##0.00);_(* \"-\"??_);_(@_)",
            "_-* #,##0.00_-;-* #,##0.00_-;_-* \"-\"??_-;_-@_-",
        ),
        44 => own(
            "_($* #,##0.00_);_($* (#,##0.00);_($* \"-\"??_);_(@_)",
            "_-₺* #,##0.00_-;-₺* #,##0.00_-;_-₺* \"-\"??_-;_-@_-",
        ),
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => "General",
    }
}

/// Rakamın yerini tutan boşluk; genişliği rakamınkidir.
const BLANK: char = '\u{2007}';

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Digit(char),
    Point,
    Comma,
    Percent,
    Exp(bool),
    Slash,
    /// Kesrin biçimde yazan paydası (`# ??/16`).
    Den(i64),
    Text,
    General,
    Lit(String),
    /// Tarih harfleri: harf ve adet.
    Date(char, usize),
    /// `e` (dönemin yılı) ve `g` (dönemin adı); tarih biçiminde değilse düz yazıdır.
    Era(String),
    Elapsed(char, usize),
    /// `AM/PM` ya da `A/P`, yazıldığı gibi.
    AmPm(String),
}

#[derive(Debug, Clone, Default)]
struct Section {
    toks: Vec<Tok>,
    color: Option<Ink>,
    cond: Option<(String, f64)>,
    lang: Lang,
    /// Bilgisayarın uzun tarihi (`[$-F800]`) ya da saati (`[$-F400]`): yazılan biçime bakılmaz.
    system: Option<char>,
}

fn tokenize(code: &str) -> Vec<Section> {
    let c: Vec<char> = code.chars().collect();
    let mut out = vec![Section::default()];
    let mut i = 0;
    let lit = |s: &mut Section, t: &str| match s.toks.last_mut() {
        Some(Tok::Lit(l)) => l.push_str(t),
        _ => s.toks.push(Tok::Lit(t.to_owned())),
    };
    while i < c.len() {
        let s = out.last_mut().expect("en az bir bölüm");
        let ch = c[i];
        i += 1;
        match ch {
            ';' => out.push(Section::default()),
            '"' => {
                let end = c[i..]
                    .iter()
                    .position(|&x| x == '"')
                    .map_or(c.len(), |p| i + p);
                lit(s, &c[i..end].iter().collect::<String>());
                i = end + 1;
            }
            '\\' | '!' => {
                if let Some(x) = c.get(i) {
                    lit(s, &x.to_string());
                }
                i += 1;
            }
            '_' => {
                lit(s, " ");
                i += 1;
            }
            '*' => {
                if let Some(x) = c.get(i) {
                    lit(s, &format!("{FILL}{x}"));
                }
                i += 1;
            }
            '[' => {
                let end = c[i..]
                    .iter()
                    .position(|&x| x == ']')
                    .map_or(c.len(), |p| i + p);
                let inner: String = c[i..end].iter().collect();
                i = end + 1;
                bracket(s, &inner);
            }
            '0' | '#' | '?' => s.toks.push(Tok::Digit(ch)),
            '1'..='9' if over(&s.toks) => {
                let n = c[i..].iter().take_while(|x| x.is_ascii_digit()).count();
                let den: String = c[i - 1..i + n].iter().collect();
                match den.parse() {
                    Ok(d) if n < 9 => s.toks.push(Tok::Den(d)),
                    _ => lit(s, &den),
                }
                i += n;
            }
            '.' => s.toks.push(Tok::Point),
            ',' => s.toks.push(Tok::Comma),
            '%' => s.toks.push(Tok::Percent),
            '/' => s.toks.push(Tok::Slash),
            '@' => s.toks.push(Tok::Text),
            'E' | 'e' if matches!(c.get(i), Some('+' | '-')) => {
                s.toks.push(Tok::Exp(c[i] == '+'));
                i += 1;
            }
            'G' | 'g' if starts(&c, i - 1, "general") => {
                s.toks.push(Tok::General);
                i += 6;
            }
            // Takvim: `B1` bizimki, `B2` hicrî; hicrî çevrilmez, tarih bizim takvimle yazılır.
            'B' | 'b' if matches!(c.get(i), Some('1' | '2')) && s.toks.is_empty() => i += 1,
            'A' | 'a' if starts(&c, i - 1, "am/pm") || starts(&c, i - 1, "a/p") => {
                let n = if starts(&c, i - 1, "a/p") { 3 } else { 5 };
                s.toks.push(Tok::AmPm(c[i - 1..i - 1 + n].iter().collect()));
                i += n - 1;
            }
            // `aaa`, `aaaa`: haftanın günü (Japonca, Çince ve Korece belgelerde).
            'A' | 'a' if starts(&c, i - 1, "aaa") => {
                let rest = c[i..].iter();
                let n = rest.take_while(|x| matches!(x, 'a' | 'A')).count();
                s.toks.push(Tok::Date('a', n + 1));
                i += n;
            }
            _ if "ymdhseg".contains(ch.to_ascii_lowercase()) => {
                let k = ch.to_ascii_lowercase();
                let n = c[i..]
                    .iter()
                    .take_while(|x| x.to_ascii_lowercase() == k)
                    .count();
                s.toks.push(match k {
                    'e' | 'g' => Tok::Era(c[i - 1..i + n].iter().collect()),
                    _ => Tok::Date(k, n + 1),
                });
                i += n;
            }
            _ => lit(s, &ch.to_string()),
        }
    }
    out.iter_mut().for_each(Section::settle);
    out
}

/// Kesir çizgisinden sonra mıyız? Boşluklar atlanır.
fn over(toks: &[Tok]) -> bool {
    let blank = |t: &&Tok| matches!(t, Tok::Lit(l) if l.trim().is_empty());
    toks.iter().rev().find(|t| !blank(t)) == Some(&Tok::Slash)
}

fn starts(c: &[char], at: usize, what: &str) -> bool {
    let n = what.chars().count();
    c.len() >= at + n
        && c[at..at + n]
            .iter()
            .collect::<String>()
            .eq_ignore_ascii_case(what)
}

fn bracket(s: &mut Section, inner: &str) {
    if let Some(rest) = inner.strip_prefix('$') {
        let (sym, code) = rest.split_once('-').unwrap_or((rest, ""));
        if !sym.is_empty() {
            s.toks.push(Tok::Lit(sym.to_owned()));
        }
        match code.to_lowercase().as_str() {
            "" => {}
            "f800" | "x-sysdate" => s.system = Some('d'),
            "f400" | "x-systime" => s.system = Some('t'),
            code => s.lang = Lang::read(code),
        }
        return;
    }
    let lower = inner.to_lowercase();
    let color = match lower.as_str() {
        "black" => Some("000000"),
        "blue" => Some("0000FF"),
        "cyan" => Some("00FFFF"),
        "green" => Some("00FF00"),
        "magenta" => Some("FF00FF"),
        "red" => Some("FF0000"),
        "white" => Some("FFFFFF"),
        "yellow" => Some("FFFF00"),
        _ => None,
    };
    let numbered = lower
        .strip_prefix("color")
        .and_then(|n| n.trim().parse().ok())
        .filter(|n| (1..=56).contains(n));
    if let Some(ink) = color.map(Ink::Rgb).or(numbered.map(Ink::Numbered)) {
        s.color = Some(ink);
        return;
    }
    if let Some(k) = lower.chars().next().filter(|k| "hms".contains(*k)) {
        if lower.chars().all(|x| x == k) {
            s.toks.push(Tok::Elapsed(k, lower.len()));
            return;
        }
    }
    let ops = inner.trim_start_matches(['<', '>', '=']);
    let op = &inner[..inner.len() - ops.len()];
    if let (false, Ok(v)) = (op.is_empty(), ops.trim().parse()) {
        s.cond = Some((op.to_owned(), v));
    }
}

impl Section {
    /// Yalnız renk ya da koşul yazan bölüm "Genel"dir. `e` ve `g` ancak tarih biçiminde ya da tek
    /// başlarına dönemi yazar; payda da ancak sayı biçiminde paydadır.
    fn settle(&mut self) {
        if self.toks.is_empty() && (self.color.is_some() || self.cond.is_some()) {
            self.toks.push(Tok::General);
        }
        let date = self.is_date() || matches!(self.toks[..], [Tok::Era(_)]);
        let digit = |t: &Tok| matches!(t, Tok::Digit(_) | Tok::Den(_));
        let slash = self.toks.iter().position(|t| *t == Tok::Slash);
        let sides = slash.map(|p| self.toks.split_at(p));
        // İki yanında da basamak yoksa `/` kesir çizgisi değildir.
        let over = sides.is_some_and(|(a, b)| a.iter().any(digit) && b.iter().any(digit));
        for t in &mut self.toks {
            match t {
                Tok::Era(e) if date => {
                    let k = if e.starts_with(['e', 'E']) { 'e' } else { 'g' };
                    *t = Tok::Date(k, e.len());
                }
                Tok::Era(e) => *t = Tok::Lit(std::mem::take(e)),
                Tok::Den(d) if date => *t = Tok::Lit(d.to_string()),
                Tok::Slash if !date && !over => *t = Tok::Lit("/".into()),
                _ => {}
            }
        }
    }

    fn is_date(&self) -> bool {
        let when = |t: &Tok| matches!(t, Tok::Date(..) | Tok::Elapsed(..) | Tok::AmPm(_));
        self.system.is_some() || self.toks.iter().any(when)
    }

    /// Koşul yalnız eksi sayılarda tutabiliyor mu? O zaman işareti bölümün kendisi yazar.
    fn only_negative(&self) -> Option<bool> {
        self.cond.as_ref().map(|(op, x)| match op.as_str() {
            "<" => *x <= 0.0,
            "<=" | "=" => *x < 0.0,
            _ => false,
        })
    }

    /// Koşulun dışında yalnız eksi sayılar mı kalıyor?
    fn rest_negative(&self) -> Option<bool> {
        self.cond.as_ref().map(|(op, x)| match op.as_str() {
            ">=" => *x <= 0.0,
            ">" | "<>" => *x < 0.0,
            _ => false,
        })
    }

    /// Bölümün koşulu tutuyor mu? Koşulsuz bölümde `None`.
    fn holds(&self, v: f64) -> Option<bool> {
        self.cond.as_ref().map(|(op, x)| match op.as_str() {
            "<" => v < *x,
            "<=" => v <= *x,
            ">" => v > *x,
            ">=" => v >= *x,
            "<>" => v != *x,
            _ => v == *x,
        })
    }
}

pub(crate) fn is_date(code: &str) -> bool {
    tokenize(code).first().is_some_and(Section::is_date)
}

pub(crate) fn text(value: &str, code: &str) -> Shown {
    let secs = tokenize(code);
    // Dördüncü bölüm hep yazılarındır: boşsa (`;;;`) yazı gizlenir, `@` yoksa yalnız kendisi yazılır.
    let sec = secs
        .get(3)
        .or_else(|| secs.iter().rev().find(|s| s.toks.contains(&Tok::Text)));
    let Some(sec) = sec else {
        return Shown {
            text: value.to_owned(),
            ..Default::default()
        };
    };
    let text = sec
        .toks
        .iter()
        .map(|t| match t {
            Tok::Text | Tok::General => value,
            Tok::Lit(l) => l,
            _ => "",
        })
        .collect();
    shown(text, sec)
}

/// Sayıyı yazan bölüm.
enum Pick {
    /// Sırası ve eksi işaretinin bölümün kendisine bırakıldığı.
    Section(usize, bool),
    /// Tek bölümün koşulu tutmadı: sayı "Genel" yazılır.
    General,
    /// İki bölümün koşulu da tutmadı: Excel hücreyi `#` ile doldurur.
    Hashes,
}

/// Eksi işaretini, yalnız eksi sayılara düşen bölüm kendisi yazar; bölüm başka sayıları da
/// kapsıyorsa işaret başa konur (`[>=1000]0.0,"K";[>=10]0;0` ile −5000 → "-5000").
fn pick(secs: &[Section], v: f64) -> Pick {
    // Dörtten az bölümde `@` yazan sonuncusu yalnız yazılar içindir.
    let n = match secs {
        [_, .., last] if secs.len() < 4 && last.toks.contains(&Tok::Text) => secs.len() - 1,
        _ => secs.len().min(3),
    };
    let (first, told) = (&secs[0], secs[0].cond.is_some());
    if first
        .holds(v)
        .unwrap_or(n == 1 || v > 0.0 || (n == 2 && v == 0.0))
    {
        return Pick::Section(0, n > 1 && first.only_negative() == Some(true));
    }
    if n == 1 {
        return Pick::General;
    }
    if secs[1].holds(v).unwrap_or(v < 0.0 || (n == 2 && told)) {
        let rest = first.rest_negative().filter(|_| n == 2).unwrap_or(true);
        // Kendi eksisini ya da ayracını yazan bölüme ikinci bir işaret konmaz.
        let written = |t: &Tok| matches!(t, Tok::Lit(l) if l.contains(['-', '(', '−']));
        let own = rest || secs[1].toks.iter().any(written);
        return Pick::Section(1, secs[1].only_negative().unwrap_or(own));
    }
    if n == 2 {
        return Pick::Hashes;
    }
    Pick::Section(2, false)
}

/// Biçimi hangi programın kuralıyla okuyacağımız: kesrin seçimi, takvimin başı ve eksi süreler ayrıdır.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Rule {
    /// 1900 ya da 1904 takvimiyle (`true`).
    Excel(bool),
    /// Takvim düzdür: 0 günü 30 Aralık 1899'dur, ondan öncesi de vardır.
    LibreOffice,
}

impl From<bool> for Rule {
    fn from(date1904: bool) -> Self {
        Rule::Excel(date1904)
    }
}

/// Gösterilemeyen sayı: hücre `#` ile dolar.
fn hashes() -> Shown {
    Shown {
        text: "#".into(),
        fill: Some((0, '#')),
        ..Default::default()
    }
}

/// `rule`: Excel belgesinde yalnız takvimi (`date1904`) yeter.
pub(crate) fn number(v: f64, code: &str, l: Locale, rule: impl Into<Rule>) -> Shown {
    let rule = rule.into();
    let secs = tokenize(code);
    let (idx, own_sign) = match pick(&secs, v) {
        Pick::Section(i, own) => (i, own),
        Pick::General => {
            return Shown {
                text: general(v, l),
                general: true,
                ..Default::default()
            }
        }
        Pick::Hashes => return hashes(),
    };
    let sec = &secs[idx];
    if sec.toks.contains(&Tok::Text) {
        // Yazı bölümü sayıya uygulanmaz: sayı "Genel" yazılır, yalnız yazı gibi sola yaslanır.
        return Shown {
            text: general(v, l),
            color: sec.color,
            as_text: true,
            ..Default::default()
        };
    }
    if let Some(kind) = sec.system {
        let mut s = number(v, system(kind, l), l, rule);
        s.color = s.color.or(sec.color);
        return s;
    }
    let shown = |text| shown(text, sec);
    let (x, minus) = (v.abs(), v < 0.0 && !own_sign);
    if sec.is_date() {
        // LibreOffice'te yalnız geçen süre (`[h]`) eksi olur; saat ve tarih takvimde geriye gider.
        let span = |t: &Tok| matches!(t, Tok::Elapsed(..));
        let back = minus && rule == Rule::LibreOffice && !sec.toks.iter().any(span);
        let own = own_sign && rule != Rule::Excel(false);
        return match date(if back { v } else { x }, sec, l, rule) {
            Some(t) if v >= 0.0 || own || back => shown(t),
            Some(t) if rule != Rule::Excel(false) => shown(format!("-{t}")),
            // Takvimde olmayan günü Excel göstermez.
            _ => hashes(),
        };
    }
    let toks = &sec.toks;
    let has = |f: fn(&Tok) -> bool| toks.iter().any(f);
    let (body, keep) = if toks.contains(&Tok::General) {
        let body = general(x, l);
        let write = |t: &Tok| match t {
            Tok::General => body.clone(),
            Tok::Lit(s) => s.clone(),
            _ => String::new(),
        };
        (toks.iter().map(write).collect(), true)
    } else if !has(|t| matches!(t, Tok::Digit(_) | Tok::Den(_))) {
        // Yalnız yazı: eksi sayıda Excel işareti yazının başına koyar.
        let body = seat("", toks, None);
        let keep = !body.trim().is_empty();
        (body, keep)
    } else if toks.contains(&Tok::Slash) {
        fraction(x, toks, l, rule)
    } else {
        // "-0,00" yazılmaz.
        fixed(x, toks, l)
    };
    shown(if minus && keep {
        format!("-{body}")
    } else {
        body
    })
}

/// Bilgisayarın uzun tarihi ve saati (Windows'un o bölgedeki ayarı).
fn system(kind: char, l: Locale) -> &'static str {
    match (kind, l) {
        ('d', Locale::En) => "dddd, mmmm d, yyyy",
        ('d', Locale::Tr) => "d mmmm yyyy dddd",
        ('d', Locale::Other(r)) => r.long,
        (_, Locale::En) => "h:mm:ss AM/PM",
        (_, Locale::Tr) => "hh:mm:ss",
        (_, Locale::Other(r)) => r.time,
    }
}

/// Onluk basamaklar ve ondalık noktanın yeri: `0.d1d2… × 10^exp`. Excel gibi 15 anlamlı basamak.
fn digits(v: f64) -> (Vec<u8>, i32) {
    // Ölçekleme (yüzde) çok büyük sayıyı sonsuza taşıyabilir.
    if v == 0.0 || !v.is_finite() {
        return (vec![], 0);
    }
    let s = format!("{v:.14e}");
    let (m, e) = s.split_once('e').expect("bilimsel gösterim");
    let mut d: Vec<u8> = m
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| b - b'0')
        .collect();
    while d.last() == Some(&0) {
        d.pop();
    }
    (d, e.parse::<i32>().unwrap_or(0) + 1)
}

/// Tam ve ondalık kısım; yarım yukarı yuvarlanır (ikili gösterimin değil yazılan sayının yarısı).
fn round(v: f64, places: usize) -> (String, String) {
    let (d, exp) = digits(v);
    let keep = exp + places as i32;
    let mut all: Vec<u8> = Vec::new();
    // Baştaki sıfırlar (0,00123 gibi) ve yuvarlama basamağı için bir hane.
    all.push(0);
    for i in exp.min(0)..keep {
        all.push(if i < 0 && exp <= 0 {
            0
        } else {
            d.get(i as usize).copied().unwrap_or(0)
        });
    }
    if exp <= 0 {
        // `exp..0` arası sıfırlar ondalık kısma aittir; yeniden kur.
        all.clear();
        all.push(0);
        for i in 0..places as i32 {
            let k = i + exp;
            all.push(if k < 0 {
                0
            } else {
                d.get(k as usize).copied().unwrap_or(0)
            });
        }
    }
    let next = if keep < 0 {
        0
    } else {
        d.get(keep as usize).copied().unwrap_or(0)
    };
    if next >= 5 {
        for x in all.iter_mut().rev() {
            if *x == 9 {
                *x = 0;
            } else {
                *x += 1;
                break;
            }
        }
    }
    let s: String = all.iter().map(|x| (b'0' + x) as char).collect();
    let (int, frac) = s.split_at(s.len() - places);
    (int.trim_start_matches('0').to_owned(), frac.to_owned())
}

/// Excel'in "Genel" biçimi: hücrede en çok 11 karakter.
pub(crate) fn general(v: f64, l: Locale) -> String {
    if v == 0.0 || !v.is_finite() {
        return "0".into();
    }
    general_choices(v, l).next().unwrap_or_default()
}

/// Genel biçimin giderek kısalan yazılışları: ondalıklar birer birer azalır, sonra bilimsel yazım.
/// 0,0001'den küçük sayı, basamaklarının hepsi 11 karaktere sığıyorsa (0,00001) düz yazılır.
pub(crate) fn general_choices(v: f64, l: Locale) -> impl Iterator<Item = String> {
    let a = v.abs();
    let tiny = (1e-9..1e-4)
        .contains(&a)
        .then(|| plain(v, 12, l))
        .filter(|t| t.trim_start_matches('-').len() <= 11);
    let plain = (v == 0.0 || (1e-4..1e11).contains(&a)).then(|| {
        let places = (10 - digits(a).1.max(1)).max(0) as usize;
        (0..=places).rev().map(move |p| plain(v, p, l))
    });
    let short = (0..=5).rev().map(move |p| scientific(v, p, l));
    tiny.into_iter()
        .chain(plain.into_iter().flatten())
        .chain(short)
}

fn plain(v: f64, places: usize, l: Locale) -> String {
    let (int, frac) = round(v.abs(), places);
    let int = if int.is_empty() { "0" } else { &int };
    let frac = frac.trim_end_matches('0');
    let sign = if v < 0.0 && (int != "0" || !frac.is_empty()) {
        "-"
    } else {
        ""
    };
    if frac.is_empty() {
        format!("{sign}{int}")
    } else {
        format!("{sign}{int}{}{frac}", marks(l).decimal)
    }
}

fn scientific(v: f64, places: usize, l: Locale) -> String {
    let (d, exp) = digits(v.abs());
    let mut e = exp - 1;
    let lead = d.iter().fold(0f64, |s, &x| s * 10.0 + f64::from(x))
        / 10f64.powi(d.len().max(1) as i32 - 1);
    let (mut int, frac) = round(lead, places);
    if int == "10" {
        int = "1".into();
        e += 1;
    }
    let frac = frac.trim_end_matches('0');
    let point = if frac.is_empty() {
        String::new()
    } else {
        format!("{}{frac}", marks(l).decimal)
    };
    let sign = if v < 0.0 { "-" } else { "" };
    let es = if e < 0 { '-' } else { '+' };
    format!("{sign}{int}{point}E{es}{:02}", e.abs())
}

/// Kesinliği koruyan yazım (CSV): 15 anlamlı basamak, binlik ayırıcı yok.
pub(crate) fn precise(v: f64, l: Locale) -> String {
    if v == 0.0 || !v.is_finite() {
        return "0".into();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    let (d, exp) = digits(v.abs());
    let ds: String = d.iter().map(|x| (b'0' + x) as char).collect();
    let point = marks(l).decimal;
    if !(-9..=21).contains(&exp) {
        let (a, b) = ds.split_at(1);
        let b = if b.is_empty() {
            String::new()
        } else {
            format!("{point}{b}")
        };
        return format!("{sign}{a}{b}E{:+}", exp - 1);
    }
    if exp <= 0 {
        format!("{sign}0{point}{}{ds}", "0".repeat(-exp as usize))
    } else if d.len() as i32 <= exp {
        format!("{sign}{ds}{}", "0".repeat((exp - d.len() as i32) as usize))
    } else {
        let (a, b) = ds.split_at(exp as usize);
        format!("{sign}{a}{point}{b}")
    }
}

/// Basamakları yer tutuculara sağdan sola yerleştirir; sığmayanlar en soldaki yere yazılır.
fn seat(digits: &str, toks: &[Tok], group: Option<Group>) -> String {
    let digits: Vec<char> = digits.chars().collect();
    let is_digit = |t: &Tok| matches!(t, Tok::Digit(_));
    let first = toks.iter().position(is_digit).unwrap_or(toks.len());
    let (mut left, mut placed) = (digits.len(), 0);
    let mut rev: Vec<char> = Vec::new();
    let mut put = |c: char, rev: &mut Vec<char>| {
        if let Some(g) = group.filter(|g| g.cuts(placed)) {
            rev.push(if c == BLANK { ' ' } else { g.mark });
        }
        placed += 1;
        rev.push(c);
    };
    for (i, t) in toks.iter().enumerate().rev() {
        match t {
            Tok::Digit(k) => {
                if left > 0 {
                    left -= 1;
                    put(digits[left], &mut rev);
                } else if *k == '0' {
                    put('0', &mut rev);
                } else if *k == '?' {
                    put(BLANK, &mut rev);
                }
                while i == first && left > 0 {
                    left -= 1;
                    put(digits[left], &mut rev);
                }
            }
            Tok::Lit(s) => rev.extend(s.chars().rev()),
            Tok::Percent => rev.push('%'),
            // Basamaktan önceki virgül ayırıcı değil, düz yazıdır.
            Tok::Comma if i < first => rev.push(','),
            _ => {}
        }
    }
    rev.into_iter().rev().collect()
}

/// Basamakların arasında virgül varsa binlikler ayrılır.
fn grouped(int: &[Tok]) -> bool {
    let digit = |t: &Tok| matches!(t, Tok::Digit(_));
    let (first, last) = (int.iter().position(digit), int.iter().rposition(digit));
    let (Some(a), Some(b)) = (first, last) else {
        return false;
    };
    int[a..b].contains(&Tok::Comma)
}

/// Ondalık ya da bilimsel yazım ve sayının yazılan basamaklarında sıfırdan başkası olup olmadığı.
fn fixed(mut x: f64, toks: &[Tok], l: Locale) -> (String, bool) {
    let m = marks(l);
    let is_digit = |t: &Tok| matches!(t, Tok::Digit(_));
    let exp_at = toks.iter().position(|t| matches!(t, Tok::Exp(_)));
    let mantissa = &toks[..exp_at.unwrap_or(toks.len())];
    let last_digit = mantissa.iter().rposition(is_digit).unwrap_or(0);
    let point = mantissa.iter().position(|t| *t == Tok::Point);
    let int_end = point.unwrap_or(mantissa.len());
    let int_last = mantissa[..int_end].iter().rposition(is_digit).unwrap_or(0);
    // Basamaklardan sonraki her virgül sayıyı binde bire küçültür.
    let scale = mantissa
        .iter()
        .enumerate()
        .filter(|(i, t)| **t == Tok::Comma && (*i > last_digit || (*i > int_last && *i < int_end)))
        .count();
    x /= 1000f64.powi(scale as i32);
    x *= 100f64.powi(toks.iter().filter(|t| **t == Tok::Percent).count() as i32);

    let places = mantissa[int_end..].iter().filter(|t| is_digit(t)).count();
    let int_marks = mantissa[..int_end].iter().filter(|t| is_digit(t)).count();
    let mut exponent = 0i32;
    if exp_at.is_some() && x != 0.0 {
        let step = int_marks.max(1) as i32;
        let e = digits(x).1 - 1;
        exponent = if step > 1 {
            e.div_euclid(step) * step
        } else {
            e
        };
        x /= 10f64.powi(exponent);
        if round(x, places).0.len() > step as usize {
            exponent += step;
            x /= 10f64.powi(step);
        }
    }
    let (int, frac) = round(x, places);
    let nonzero = [&int, &frac].iter().any(|s| s.contains(|c| c != '0'));
    let group = grouped(&mantissa[..int_end]).then_some(m.group);
    let mut out = seat(&int, &mantissa[..int_end], group);
    // `.00`: tam kısma yer ayrılmamışsa noktanın önüne yazılır.
    if int_marks == 0 {
        out += &int;
    }
    if point.is_some() {
        out.push(m.decimal);
        // Sayının bittiği yerden sonra `#` hiçbir şey, `?` basamak genişliğinde boşluk yazar.
        let end = frac.trim_end_matches('0').len();
        let mut digits = frac.chars().enumerate();
        for t in &mantissa[int_end + 1..] {
            match t {
                Tok::Digit(k) => match digits.next() {
                    Some((i, c)) if i < end || *k == '0' => out.push(c),
                    _ if *k == '?' => out.push(BLANK),
                    _ => {}
                },
                Tok::Lit(s) => out += s,
                Tok::Percent => out.push('%'),
                _ => {}
            }
        }
    }
    if let Some((Tok::Exp(plus), tail)) = exp_at.and_then(|at| toks[at..].split_first()) {
        out.push('E');
        if exponent < 0 {
            out.push('-');
        } else if *plus {
            out.push('+');
        }
        let power = exponent.abs().to_string();
        if !tail.iter().any(is_digit) {
            out += &power;
        }
        out += &seat(&power, tail, None);
    }
    (out, nonzero)
}

/// Kesir ve eksi işaretinin yazılıp yazılmayacağı. Tam kısım ayrı yazılıyorsa ve kesir sıfıra
/// yuvarlanıyorsa yeri boş kalır ("1    ").
fn fraction(x: f64, toks: &[Tok], l: Locale, rule: Rule) -> (String, bool) {
    let digit = |t: &Tok| matches!(t, Tok::Digit(_));
    let slash = toks.iter().position(|t| *t == Tok::Slash).unwrap_or(0);
    // Pay çizgiden önceki bitişik yer tutuculardır; onlardan önce de varsa tam kısmındır.
    let num_end = toks[..slash].iter().rposition(digit).map_or(0, |i| i + 1);
    let num = toks[..num_end]
        .iter()
        .rposition(|t| !digit(t))
        .map_or(0, |i| i + 1);
    let mixed = toks[..num].iter().any(digit);
    let given = |t: &Tok| digit(t) || matches!(t, Tok::Den(_));
    let den = slash + toks[slash..].iter().position(given).unwrap_or(0);
    let den_end = den + toks[den..].iter().take_while(|t| given(t)).count().max(1);

    // Excel önce tam kısmı ayırır: 1,15 onda birlerle "1 1/10", 0,95 "1" olur.
    let base = if mixed { x.floor() } else { 0.0 };
    let limit = 10f64.powi((den_end - den).min(7) as i32) - 1.0;
    let (top, bottom) = match toks[den] {
        _ if x >= 1e15 => (if mixed { 0.0 } else { x }, 1.0),
        Tok::Den(d) => {
            let top = (x - base) * d as f64;
            // Tam ortadaki sayıyı LibreOffice aşağı yuvarlar.
            let down = rule == Rule::LibreOffice && top.fract() == 0.5;
            (if down { top.floor() } else { top.round() }, d as f64)
        }
        _ if rule == Rule::LibreOffice => nearest(x - base, limit),
        _ => convergent(x - base, limit),
    };
    let (whole, top) = if mixed && top == bottom {
        (base + 1.0, 0.0)
    } else {
        (base, top)
    };
    let zeros = |run: &[Tok]| run.iter().filter(|t| **t == Tok::Digit('0')).count();
    let hidden = mixed && top == 0.0 && zeros(&toks[num..num_end]) == 0;
    let int = match whole {
        w if w > 0.0 => format!("{w:.0}"),
        _ if hidden => "0".into(),
        _ => String::new(),
    };
    let group = grouped(&toks[..num]).then_some(marks(l).group);
    let last = toks[..num].iter().rposition(digit);
    // Görünmeyen parçanın yeri: `?` ile boşluk kalır, `#` ile hiç kalmaz.
    let tight = toks[num..num_end].iter().all(|t| *t == Tok::Digit('#'));
    let blank = |t: &Tok| match t {
        Tok::Digit('#') => String::new(),
        Tok::Digit(_) => BLANK.to_string(),
        Tok::Den(d) => d.to_string().chars().map(|_| BLANK).collect(),
        Tok::Lit(_) | Tok::Slash if tight => String::new(),
        Tok::Lit(s) => " ".repeat(s.chars().count()),
        _ => " ".into(),
    };
    let gone = |i: usize| hidden || (int.is_empty() && toks[i] != Tok::Digit('0'));
    let (head, gap) = match last {
        Some(i) if gone(i) => toks[..num].split_at(i + 1),
        _ => (&toks[..num], &toks[..0]),
    };
    let mut out = seat(&int, head, group);
    out.extend(gap.iter().map(blank));
    if hidden {
        out.extend(toks[num..den_end].iter().map(blank));
    } else {
        out += &seat(&format!("{top:.0}"), &toks[num..num_end], None);
        for t in &toks[num_end..den] {
            match t {
                Tok::Lit(s) => out += s,
                Tok::Slash => out.push('/'),
                _ => {}
            }
        }
        // Payda sola yaslanır; `0` başına sıfır koyar.
        let text = format!("{bottom:.0}");
        let run = &toks[den..den_end];
        out += &format!("{text:0>0$}", zeros(run));
        let spare = run.iter().skip(text.len());
        out.extend(spare.filter(|t| **t == Tok::Digit('?')).map(|_| BLANK));
    }
    for t in &toks[den_end..] {
        match t {
            Tok::Lit(s) => out += s,
            Tok::Percent => out.push('%'),
            _ => {}
        }
    }
    // Sıfıra yuvarlanan kesirde Excel işareti bırakır ("-0"), LibreOffice bırakmaz.
    let keep = rule != Rule::LibreOffice || whole > 0.0 || top > 0.0;
    (out, keep)
}

/// LibreOffice'in kesri: paydası `limit`i aşmayan en yakın kesir. Zincir kesrin sınırdan önceki son
/// yaklaşığı ya da onunla sınırı aşan arasında kalandır.
fn nearest(x: f64, limit: f64) -> (f64, f64) {
    let (mut before, mut last) = ((0.0, 1.0), (1.0, 0.0));
    let mut b = x;
    loop {
        let a = b.floor();
        let now = (a * last.0 + before.0, a * last.1 + before.1);
        if now.1 > limit {
            let k = ((limit - before.1) / last.1).floor();
            let mid = (k * last.0 + before.0, k * last.1 + before.1);
            let off = |f: (f64, f64)| (x - f.0 / f.1).abs();
            return if off(mid) < off(last) { mid } else { last };
        }
        (before, last) = (last, now);
        if b - a < 5e-8 {
            return last;
        }
        b = 1.0 / (b - a);
    }
}

/// Excel'in kesri: zincir kesrin, paydası `limit`i aşmayan son yaklaşığı. En yakın kesir değildir:
/// 12,3 tek basamakla "12 1/3" yazılır, "12 2/7" değil.
fn convergent(x: f64, limit: f64) -> (f64, f64) {
    let (mut before, mut last, mut now) = ((0.0, 1.0), (1.0, 0.0), (0.0, 0.0));
    let mut b = x;
    while last.1 < limit {
        let a = b.floor();
        now = (a * last.0 + before.0, a * last.1 + before.1);
        if b - a < 5e-8 {
            break;
        }
        b = 1.0 / (b - a);
        (before, last) = (last, now);
    }
    if now.1 <= limit {
        now
    } else if last.1 <= limit {
        last
    } else {
        before
    }
}

/// Gün sayısı → (yıl, ay, gün, haftanın günü). Excel 1900'ü yanlışlıkla artık yıl sayar.
pub(crate) fn civil(serial: i64, date1904: bool) -> (i64, usize, u32, usize) {
    if !date1904 && serial == 60 {
        return (1900, 2, 29, 3);
    }
    if !date1904 && serial == 0 {
        // Excel boş tarihi 0 Ocak 1900 gösterir.
        return (1900, 1, 0, 6);
    }
    let unix = if date1904 {
        serial - 24107
    } else if serial < 60 {
        serial - 25568
    } else {
        serial - 25569
    };
    let z = unix + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    // 1900'ün ilk iki ayında Excel'in haftanın günü takvimden bir geridedir.
    let week = if date1904 || serial > 60 {
        (unix + 4).rem_euclid(7)
    } else {
        (serial - 1).rem_euclid(7)
    };
    (year, month as usize, day, week as usize)
}

/// `day`den `n` birim sonrası; ayın son günü aşılmaz.
pub(crate) fn later(day: i64, unit: char, n: i64) -> i64 {
    if unit == 'd' {
        return day + n;
    }
    let (y, m, d, _) = civil(day, false);
    let months = y * 12 + m as i64 - 1 + if unit == 'y' { n * 12 } else { n };
    let (y, m) = (months.div_euclid(12), months.rem_euclid(12) + 1);
    let first = |y: i64, m: i64| {
        crate::Moment {
            year: y as i32,
            month: m as u32,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        }
        .serial() as i64
    };
    let next = if m == 12 {
        first(y + 1, 1)
    } else {
        first(y, m + 1)
    };
    (first(y, m) + i64::from(d) - 1).min(next - 1)
}

const MAX_SERIAL: f64 = 2_958_466.0;

/// Günün `per` parçaya bölünmüş sayısı; yarım yukarı. Saklanan sayının tam değeriyle hesaplanır:
/// 3661,25 saniye yarımın hemen altında saklandığı için Excel onu `ss.0` ile 1,2 yazar.
fn ticks(v: f64, per: u64) -> i64 {
    let bits = v.to_bits();
    let raw = (bits >> 52 & 0x7FF) as i32;
    let mantissa = (bits & ((1 << 52) - 1)) | u64::from(raw > 0) << 52;
    let down = 1075 - raw.max(1);
    let x = u128::from(mantissa) * u128::from(per);
    match down {
        ..=0 => (v * per as f64) as i64,
        1..=127 => (((x >> (down - 1)) + 1) >> 1) as i64,
        _ => 0,
    }
}

/// Tarih ve saat, `YYYY-AA-GG SS:DD:SS` (CSV). Saniyenin kesri varsa binde bire kadar yazılır.
pub(crate) fn iso(v: f64, code: &str, date1904: bool) -> Option<String> {
    if !(0.0..MAX_SERIAL).contains(&v) {
        return None;
    }
    let sec = &tokenize(code)[0];
    let has = |ks: &str| {
        sec.system
            .is_some_and(|k| ks.contains(if k == 'd' { 'd' } else { 'h' }))
            || sec
                .toks
                .iter()
                .any(|t| matches!(t, Tok::Date(k, _) if ks.contains(*k)))
    };
    let elapsed = sec.toks.iter().any(|t| matches!(t, Tok::Elapsed(..)));
    let ms = ticks(v, 86_400_000);
    let secs = ms / 1000;
    let part = match ms % 1000 {
        0 => String::new(),
        n => format!(".{n:03}").trim_end_matches('0').to_owned(),
    };
    let (day, s) = (secs / 86_400, secs % 86_400);
    let hours = if elapsed { secs } else { s } / 3600;
    let clock = format!("{hours:02}:{:02}:{:02}{part}", s / 60 % 60, s % 60);
    if elapsed {
        return Some(clock);
    }
    let (y, m, d, _) = civil(day, date1904);
    let date = format!("{y:04}-{m:02}-{d:02}");
    Some(match (has("yde"), has("h") || has("s"), ms % 86_400_000) {
        (false, true, _) if day == 0 => clock,
        (_, false, 0) => date,
        _ => format!("{date} {clock}"),
    })
}

fn date(v: f64, sec: &Section, l: Locale, rule: Rule) -> Option<String> {
    let first = match rule {
        Rule::Excel(_) => 0.0,
        // 1 Ocak 1.
        Rule::LibreOffice => -693_593.0,
    };
    if !(first..MAX_SERIAL).contains(&v) {
        return None;
    }
    let (toks, lang) = (&sec.toks, sec.lang);
    // Ardından sıfır gelen nokta saniyenin kesridir (`ss.00`); `dd.mm.yyyy`'ninki yalnız noktadır.
    let zeros = |i: usize| {
        let after = toks[i + 1..].iter();
        after.take_while(|t| **t == Tok::Digit('0')).count().min(9)
    };
    let points = toks.iter().enumerate().filter(|(_, t)| **t == Tok::Point);
    let places = points.map(|(i, _)| zeros(i)).max().unwrap_or(0);
    let unit = 10i64.pow(places as u32);
    let ticks = ticks(v.abs(), 86_400 * unit as u64) * if v < 0.0 { -1 } else { 1 };
    let total = ticks.div_euclid(unit);
    let (day, s) = (total.div_euclid(86_400), total.rem_euclid(86_400));
    let (y, mo, d, wd) = match rule {
        Rule::Excel(date1904) => civil(day, date1904),
        // 1904 takvimi düzdür; başı 1.462 gün sonradır.
        Rule::LibreOffice => civil(day - 1462, true),
    };
    let half = toks.iter().any(|t| matches!(t, Tok::AmPm(_)));
    // `[h]` yazılmışsa sonraki `h` de geçen sürenin tamamıdır.
    let whole = |k: char| {
        toks.iter()
            .any(|t| matches!(t, Tok::Elapsed(e, _) if *e == k))
    };
    let h = s / 3600;
    let h12 = if half { (h + 11) % 12 + 1 } else { h };
    let with_day = toks.iter().any(|t| matches!(t, Tok::Date('d', 1 | 2)));
    let near = |i: usize, back: bool| -> Option<char> {
        let find = |t: &Tok| match t {
            Tok::Date(k, _) | Tok::Elapsed(k, _) => Some(*k),
            _ => None,
        };
        if back {
            toks[..i].iter().rev().find_map(find)
        } else {
            toks[i + 1..].iter().find_map(find)
        }
    };
    let mut out = String::new();
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Date('y', n) if *n <= 2 => out += &format!("{:02}", lang.year(y) % 100),
            Tok::Date('y', _) => out += &format!("{:04}", lang.year(y)),
            Tok::Date('e', n) => out += &pad(lang.era_year(y, mo, d), *n),
            Tok::Date('g', n) => out += lang.era_name(y, mo, d, *n),
            Tok::Date('m', n)
                if matches!(near(i, true), Some('h' | 's')) || near(i, false) == Some('s') =>
            {
                out += &pad(s / 60 % 60, *n);
            }
            Tok::Date('m', n @ (1 | 2)) => out += &pad(mo as i64, *n),
            Tok::Date('m', n) => out += &lang.month(l, mo, *n, with_day),
            Tok::Date('d', n @ (1 | 2)) => out += &pad(i64::from(d), *n),
            Tok::Date('d', n) => out += lang.day(l, wd, *n),
            Tok::Date('a', n) => out += &lang.weekday(l, wd, *n),
            Tok::Date('h', n) if !whole('h') => out += &pad(h12, *n),
            Tok::Date('s', n) if !whole('s') => out += &pad(s % 60, *n),
            Tok::Date('h', n) | Tok::Elapsed('h', n) => out += &pad(total / 3600, *n),
            Tok::Elapsed('m', n) => out += &pad(total / 60, *n),
            Tok::Date(_, n) | Tok::Elapsed(_, n) => out += &pad(total, *n),
            Tok::AmPm(written) => out += &lang.half(l, written, h >= 12),
            Tok::Slash => out.push(lang.date_mark(l)),
            Tok::Point if zeros(i) > 0 => {
                let n = zeros(i);
                let part = ticks.rem_euclid(unit) / 10i64.pow((places - n) as u32);
                out += &format!("{}{part:0n$}", marks(l).decimal);
            }
            Tok::Point => out.push('.'),
            Tok::Comma => out.push(','),
            Tok::Lit(s) => out += s,
            _ => {}
        }
    }
    Some(out)
}

fn pad(v: i64, n: usize) -> String {
    if n >= 2 {
        format!("{v:02}")
    } else {
        v.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn en(v: f64, code: &str) -> String {
        number(v, code, Locale::En, false).text
    }
    fn tr(v: f64, code: &str) -> String {
        number(v, code, Locale::Tr, false).text
    }

    #[test]
    fn plain_numbers() {
        for (v, code, want) in [
            (1234.5, "#,##0.00", "1,234.50"),
            (1234567.0, "#,##0", "1,234,567"),
            (0.5, "#,##0.00", "0.50"),
            (0.5, "#.##", ".5"),
            (2.675, "0.00", "2.68"),
            (1.005, "0.00", "1.01"),
            (999.996, "0.00", "1000.00"),
            (0.0049, "0.00", "0.00"),
            (0.05, "0.0", "0.1"),
            (0.00123, "0.0000", "0.0012"),
            (-0.001, "0.00", "0.00"),
            (-5.0, "0.00", "-5.00"),
            (7.0, "000", "007"),
            (0.256, "0%", "26%"),
            (0.256, "0.0%", "25.6%"),
            (1234567.0, "#,##0,", "1,235"),
            (1234567.0, "0.0,,\" M\"", "1.2 M"),
            (12345.0, "0.00E+00", "1.23E+04"),
            (0.00012, "0.0E+00", "1.2E-04"),
            (5551234.0, "000-0000", "555-1234"),
            (1.5, "# ?/?", "1 1/2"),
            (1e18, "# ?/?", "1000000000000000000    "),
            (3.0, "\"adet: \"0", "adet: 3"),
        ] {
            assert_eq!(en(v, code).replace(BLANK, " "), want, "{v} {code}");
        }
    }

    #[test]
    fn sections_and_colors() {
        let s = number(5.0, "_($* #,##0.00_)", Locale::En, false);
        assert_eq!((s.text.as_str(), s.fill), (" $5.00 ", Some((2, ' '))));
        assert_eq!(text("ad", "@*.").fill, Some((2, '.')));
        let code = "#,##0;[Red](#,##0);\"yok\"";
        assert_eq!(en(5.0, code), "5");
        let neg = number(-1500.0, code, Locale::En, false);
        let red = Some(Ink::Rgb("FF0000"));
        assert_eq!((neg.text.as_str(), neg.color), ("(1,500)", red));
        assert_eq!(en(0.0, code), "yok");
        assert_eq!(en(120.0, "[>=100]\"çok\";\"az\""), "çok");
        assert_eq!(en(20.0, "[>=100]\"çok\";\"az\""), "az");
        assert_eq!(text("ali", "\"Sn. \"@").text, "Sn. ali");
        assert_eq!(text("ali", "0.00").text, "ali");
    }

    /// `;@` yalnız yazılar içindir: sayının işareti ve biçimi değişmez.
    #[test]
    fn a_text_section_is_not_for_numbers() {
        for (v, code, want) in [
            (-1234.56, "0.00;@", "-1234.56"),
            (-0.256, "0.0%;@", "-25.6%"),
            (-1234.5, "#,##0.00\\ \"TL\";@", "-1,234.50 TL"),
            (0.0, "#,##0.00;[Red]-#,##0.00;@", "0.00"),
            (-2.0, "#,##0.00;[Red]-#,##0.00;@", "-2.00"),
            (12.34, "[<0.05]\"#\";0.0;@", "12.3"),
            (0.0, "\"var\";\"eksi\";@", "var"),
            (-7.5, "\"No \"@", "-7.5"),
        ] {
            assert_eq!(en(v, code), want, "{v} {code}");
        }
        assert_eq!(en(-0.25, "h:mm;@"), "#");
        // Dördüncü bölüm yazılarındır: boşsa yazı gizlidir, `@` yoksa yalnız kendisi görünür.
        for (code, want) in [
            (";;;", ""),
            ("0;-0;0;\"gizli\"", "gizli"),
            ("0;-0;0;[Red]General", "T"),
            ("0;-0;;@", "T"),
            ("0;-0;0", "T"),
        ] {
            assert_eq!(text("T", code).text, want, "{code}");
        }
    }

    /// Beklenenler gerçek Excel'in yayımlanmış sonuçları: SheetJS (oddities.json, 2573 sayılı
    /// bildirimdeki ekran görüntüleri), Apache POI (TestCellFormat, FormatConditionTests).
    #[test]
    fn the_minus_sign_follows_excels_section_rule() {
        let scaled = "[>=1000000]0.0,,\"M\";[>=1000]0.0,\"K\";0";
        let named = "[<=-25]General;[>=25]General;General";
        for (v, code, want) in [
            // Üçüncü bölüme düşen eksi sayı işaretini korur.
            (-5000.0, scaled, "-5000"),
            (5000.0, scaled, "5.0K"),
            (-24.0, named, "-24"),
            (-1000.0, "[>=500000]0;[<-500000](0);-", "--"),
            // Koşul yalnız eksi sayılarda tutuyorsa işareti bölüm yazar, sıfırı da kapsıyorsa Excel.
            (-26.0, named, "26"),
            (-26.0, "[<=0]General;[>=25]General;General", "-26"),
            (-5e6, "[>=1000000]0,,\"M\";[<=-1000000]-0,,\"M\";0", "-5M"),
            (-10.0, "[>=100]0.00;0.000", "-10.000"),
            (-10.0, "[>=100]0.00;0.000;0.0000", "10.000"),
            (-10.0, "[>=100]0.00;[>=10]0.000;0.0000", "-10.0000"),
            (-0.3, "[>=0]0.0;-0.0", "-0.3"),
            (-0.3, "[>0]0.0;-0.0", "-0.3"),
            // Tek bölümün koşulu tutmazsa sayı "Genel" yazılır; iki bölümde hücre `#` ile dolar.
            (11.0, "[<10]#\" Wow\"", "11"),
            (-11.0, "[< -10]#\" Wow\"", "-11 Wow"),
            (-1.5, "0.000;[>1]0.0000", "#"),
            (-3.5, "0;[Red]", "3.5"),
            (-1.0, "\"foo\"", "-foo"),
            (-5.0, "0;;0", ""),
        ] {
            assert_eq!(en(v, code), want, "{v} {code}");
        }
    }

    /// Beklenenler Apache POI'nin 54686 sayılı bildirimindeki gerçek Excel çıktıları (3.186 sayının
    /// hepsi denendi); boşluklar yer tutucularındır.
    #[test]
    fn fractions_are_the_ones_excel_prints() {
        for (v, code, want) in [
            (0.3125, "# ??/16", "  5/16"),
            (0.37, "# ??/100", " 37/100"),
            (0.37, "# ?/4", " 1/4"),
            (-1.05, "# ??/100", "-1  5/100"),
            (-0.94, "# ?/8", "-1    "),
            (-0.24, "# ?/2", "-0    "),
            (1.15, "# ?/10", "1 1/10"),
            (0.95, "# ?/10", "1     "),
            (12.3, "# ?/?", "12 1/3"),
            (-1.03, "# ??/??", "-1  1/33"),
            (1234.567, "# ???/???", "1234  55/97 "),
            (3.0, "# ?/?", "3    "),
            (0.5, "??/??", " 1/2 "),
            (0.0, "00/00", "00/01"),
            (12.3456789, "#0#00??/??", "01000/81"),
            (1.5, "# ?/? \"in\"", "1 1/2 in"),
            (1234.5, "#,##0 ?/?", "1,234 1/2"),
            // Paydası olmayan `/` düz yazıdır.
            (5.0, "0/\"ay\"", "5/ay"),
        ] {
            let got = en(v, code).replace(BLANK, " ");
            assert_eq!(got, want, "{v} {code}");
        }
    }

    /// Yazısı olmayan OpenDocument hücresi. Beklenenler LibreOffice 26.8'in aynı hücrelerden ürettiği
    /// PDF'ten; yalnız gün adlarının dili bizim.
    #[test]
    fn libreoffice_has_its_own_fractions_and_calendar() {
        let lo = |v: f64, code: &str| {
            let s = number(v, code, Locale::En, Rule::LibreOffice);
            s.text.replace(BLANK, " ").trim_end().to_owned()
        };
        for (v, code, want) in [
            (12.3, "# ?/?", "12 2/7"),
            (12.3, "?/?", "86/7"),
            (-12.3, "# ?/?", "-12 2/7"),
            (0.1, "?/?", "1/9"),
            (0.5, "?/?", "1/2"),
            (0.0, "?/?", "0/1"),
            (3.0, "# ?/?", "3"),
            (0.999, "# ?/?", "1"),
            (std::f64::consts::PI, "# ??/??", "3 14/99"),
            (-1.03, "# ??/??", "-1  2/67"),
            (1234.567, "# ???/???", "1234 512/903"),
            // Tam orta aşağı yuvarlanır, sıfır eksi olmaz.
            (7.0625, "# ?/8", "7"),
            (7.07, "# ?/8", "7 1/8"),
            (-0.001, "# ??/??", "0"),
            // 0 günü 30 Aralık 1899; 29 Şubat 1900 yok, öncesi var.
            (0.0, "dd.mm.yyyy", "30.12.1899"),
            (1.0, "ddd dd.mm.yyyy", "Sun 31.12.1899"),
            (2.0, "dd.mm.yyyy", "01.01.1900"),
            (60.0, "ddd dd.mm.yyyy", "Wed 28.02.1900"),
            (61.0, "ddd dd.mm.yyyy", "Thu 01.03.1900"),
            (46_380.0, "ddd dd.mm.yyyy", "Thu 24.12.2026"),
            (-6799.0, "ddd dd.mm.yyyy", "Thu 19.05.1881"),
            (-1.5, "ddd dd.mm.yyyy hh:mm", "Thu 28.12.1899 12:00"),
            (-1.0 / 86_400.0, "hh:mm:ss.00", "23:59:59.00"),
            // Geçen süre eksi yazılır, saat günün içinde kalır.
            (-0.0625, "[h]:mm", "-1:30"),
            (-1.0625, "[hh]:mm", "-25:30"),
            (-0.0625, "hh:mm", "22:30"),
            (-0.0625, "[h]:mm;[Red]\"eksi \"[h]:mm", "eksi 1:30"),
            (1.0625, "hh:mm", "01:30"),
        ] {
            assert_eq!(lo(v, code), want, "{v} {code}");
        }
        assert_eq!(lo(-800_000.0, "dd.mm.yyyy"), "#");
        // En yakın kesir, bütün paydalar denenerek bulunanla aynıdır.
        for i in 0..500 {
            let x = f64::from(i) * 0.013_717;
            for limit in [9.0, 99.0] {
                let (a, b) = nearest(x, limit);
                let off = |d: f64| (x - (x * d).round() / d).abs();
                let best = (1..=limit as u32).map(|d| off(f64::from(d)));
                let best = best.fold(f64::MAX, f64::min);
                assert!(
                    b <= limit && (x - a / b).abs() <= best + 1e-12,
                    "{x} {a}/{b}"
                );
            }
        }
    }

    #[test]
    fn placeholders_keep_their_room() {
        for (v, code, want) in [
            (1.1, "?.???", "1.1  "),
            (0.5, "?.??", " .5 "),
            (4.25179, "\"x\".00\"y\"000", "x4.25y179"),
            (
                12.3456789,
                "0#######0.##0##0######00######0",
                "012.3456789000",
            ),
            (1234567.0, "?,?????????", "    1,234,567"),
            (1234567.0, ",0", ",1234567"),
            (100.0, "#.##", "100."),
            (123456.789, "|0.0|E-|0|", "|1.2|E|5|"),
            (0.0, "0.00E+00", "0.00E+00"),
        ] {
            assert_eq!(en(v, code).replace(BLANK, " "), want, "{v} {code}");
        }
    }

    /// Biçimde yazan dil kullanıcınınkinden önce gelir; yazmıyorsa bilgisayarın dili geçerlidir.
    #[test]
    fn names_follow_the_language_in_the_format() {
        for (code, want) in [
            ("[$-409]d-mmm-yy;@", "1-Feb-24"),
            ("[$-809]dd mmmm yyyy", "01 February 2024"),
            ("[$-10409]m/d/yyyy", "2/1/2024"),
            ("[$-en-US]mmmm", "February"),
            ("[$-407]d. mmmm yyyy, dddd", "1. Februar 2024, Donnerstag"),
            ("[$-40C]mmmm", "février"),
            ("[$-C0A]d \"de\" mmmm \"de\" yyyy", "1 de febrero de 2024"),
            ("[$-415]d mmmm", "1 lutego"),
            ("[$-FC19]mmmm yyyy", "Февраль 2024"),
            ("[$-107041E]d/m/yyyy", "1.2.2567"),
            ("[$-411]ggge\"年\"m\"月\"", "令和6年2月"),
            ("[$-404]e/m/d", "113.2.1"),
            // Para simgesinin kodu dil değildir.
            ("[$€-2]\\ d mmmm", "€ 1 Şubat"),
            ("d mmmm yyyy", "1 Şubat 2024"),
            (
                "[$-F800]dddd\\,\\ mmmm\\ dd\\,\\ yyyy",
                "1 Şubat 2024 Perşembe",
            ),
            ("[$-F400]h:mm:ss\\ AM/PM", "18:00:00"),
            ("h:mm AM/PM", "6:00 ÖS"),
            ("[$-409]h:mm AM/PM", "6:00 PM"),
            ("h:mm a/p", "6:00 p"),
        ] {
            assert_eq!(tr(45323.75, code), want, "{code}");
        }
        let long = "[$-F800]dddd\\,\\ mmmm\\ dd\\,\\ yyyy";
        assert_eq!(en(45323.0, long), "Thursday, February 1, 2024");
        // Tarih harfi olmayan biçimde `e` ve `g` düz yazıdır.
        assert_eq!(en(5.0, "0 Gelen"), "5 Gelen");
    }

    /// Beklenenler Excel 16'nın (ExcelNumberFormat, FractionalSecondsTests) ve SheetJS'in sonuçları.
    #[test]
    fn fractions_of_a_second() {
        let s = |v: f64| v / 86_400.0;
        for (v, code, want) in [
            (
                45000.123456,
                "dd.mm.yyyy hh:mm:ss.000",
                "15.03.2023 02:57:46.598",
            ),
            (45000.123456, "dd.mm.yyyy hh:mm:ss", "15.03.2023 02:57:47"),
            (s(12.345), "mm:ss.00", "00:12.35"),
            // Saklanan sayı yarımın hemen altındadır.
            (s(3661.25), "h:mm:ss.0", "1:01:01.2"),
            (s(59.96), "mm:ss.0", "01:00.0"),
            (s(125.76), "[mm]:ss.0", "02:05.8"),
            (0.70707, "hh .00 .000", "16 .84 .848"),
            (2.3076, "s:m\" @ \"[hh]", "57:22 @ 55"),
        ] {
            assert_eq!(en(v, code), want, "{v} {code}");
        }
        assert_eq!(number(-0.25, "h:mm;-h:mm", Locale::En, true).text, "-6:00");
    }

    #[test]
    fn colors_by_name_and_number() {
        let ink = |v: f64| number(v, "[Color10]0.0%;[Color3]-0.0%", Locale::En, false).color;
        assert_eq!(ink(0.25), Some(Ink::Numbered(10)));
        assert_eq!(ink(-0.25), Some(Ink::Numbered(3)));
        // Excel 2019'un ekran görüntüsünde `[Green]` saf yeşildir.
        let green = number(1.0, "[Green]0", Locale::En, false).color;
        assert_eq!(green, Some(Ink::Rgb("00FF00")));
        assert_eq!(number(1.0, "[Color57]0", Locale::En, false).color, None);
    }

    /// Dosyanın tanımlamadığı yerleşik biçimler bilgisayarın bölgesine göre yazılır.
    #[test]
    fn built_in_formats_follow_the_region() {
        for (v, id, english, turkish) in [
            (-1234.5, 5, "($1,235)", "-₺1.235"),
            (1234.5, 7, "$1,234.50 ", "₺1.234,50"),
            (0.256, 9, "26%", "%26"),
            (0.255, 10, "25.50%", "%25,50"),
            (-0.255, 10, "-25.50%", "-%25,50"),
            (-1234.5, 40, "(1,234.50)", "-1.234,50"),
            (0.0, 43, " -   ", " -   "),
            (46391.0, 14, "1/4/2027", "4.01.2027"),
            (46391.0, 15, "4-Jan-27", "04.Oca.27"),
            (46391.5, 22, "1/4/2027 12:00", "4.01.2027 12:00"),
        ] {
            let plain = |s: String| s.replace('\u{2007}', " ");
            assert_eq!(plain(en(v, &builtin(id, Locale::En))), english, "{id}");
            assert_eq!(plain(tr(v, &builtin(id, Locale::Tr))), turkish, "{id}");
        }
        assert_eq!(builtin(163, Locale::En), "General");
        // Japonya'da kaydedilen dosyanın tarih numaraları (57) burada kısa tarihtir; sayı görünmez.
        assert_eq!(tr(46_763.0, &builtin(57, Locale::Tr)), "11.01.2028");
        for (id, same) in [
            (27, 14),
            (31, 14),
            (58, 14),
            (62, 4),
            (68, 10),
            (75, 17),
            (81, 47),
        ] {
            for l in [Locale::En, Locale::Tr, Locale::named("de-DE")] {
                assert_eq!(builtin(id, l), builtin(same, l), "{id}");
            }
        }
        // Dosyada yazan biçim yazıldığı sırada kalır.
        assert_eq!(tr(0.255, "0.00%"), "25,50%");
    }

    /// 4 Ocak 2027, 18.00. Beklenenler Windows'un o bölgedeki ayarından ve Excel'in orada yazdığından.
    #[test]
    fn every_region_writes_dates_and_numbers_its_own_way() {
        let at = |region: &str, v: f64, code: &dyn Fn(Locale) -> String| {
            let l = Locale::named(region);
            let text = number(v, &code(l), l, false).text;
            text.replace(['\u{2007}', '\u{a0}'], " ")
        };
        const DAY: f64 = 46_391.75;
        for (region, short, middle, stamp, amount) in [
            (
                "en-GB",
                "04/01/2027",
                "04-Jan-27",
                "04/01/2027 18:00",
                "1,234.50",
            ),
            (
                "de-DE",
                "04.01.2027",
                "04. Jan 27",
                "04.01.2027 18:00",
                "1.234,50",
            ),
            (
                "de-AT",
                "04.01.2027",
                "04.Jän.27",
                "04.01.2027 18:00",
                "1 234,50",
            ),
            (
                "de-CH",
                "04.01.2027",
                "04. Jan 27",
                "04.01.2027 18:00",
                "1’234.50",
            ),
            (
                "fr-FR",
                "04/01/2027",
                "04-janv-27",
                "04/01/2027 18:00",
                "1 234,50",
            ),
            (
                "es-ES",
                "04/01/2027",
                "04-ene-27",
                "04/01/2027 18:00",
                "1.234,50",
            ),
            (
                "it-IT",
                "04/01/2027",
                "04-gen-27",
                "04/01/2027 18:00",
                "1.234,50",
            ),
            (
                "pt-BR",
                "04/01/2027",
                "04/jan/27",
                "04/01/2027 18:00",
                "1.234,50",
            ),
            (
                "nl-NL",
                "4-1-2027",
                "4-jan-27",
                "4-1-2027 18:00",
                "1.234,50",
            ),
            (
                "sv-SE",
                "2027-01-04",
                "04-jan-27",
                "2027-01-04 18:00",
                "1 234,50",
            ),
            (
                "en-CA",
                "2027-01-04",
                "04-Jan-27",
                "2027-01-04 18:00",
                "1,234.50",
            ),
            (
                "ru-RU",
                "04.01.2027",
                "04.янв.27",
                "04.01.2027 18:00",
                "1 234,50",
            ),
            (
                "ja-JP",
                "2027/01/04",
                "04-Jan-27",
                "2027/01/04 18:00",
                "1,234.50",
            ),
            (
                "en-AU",
                "4/01/2027",
                "4-Jan-27",
                "4/01/2027 18:00",
                "1,234.50",
            ),
            (
                "en-IN",
                "04-01-2027",
                "04-Jan-27",
                "04-01-2027 18:00",
                "1,234.50",
            ),
        ] {
            let own = |id: u32| move |l| builtin(id, l).into_owned();
            assert_eq!(at(region, DAY, &own(14)), short, "{region}");
            assert_eq!(at(region, DAY, &own(15)), middle, "{region}");
            assert_eq!(at(region, DAY, &own(22)), stamp, "{region}");
            assert_eq!(at(region, 1234.5, &own(4)), amount, "{region}");
        }
        for (region, v, id, text) in [
            ("de-DE", DAY, 16, "04. Jan"),
            ("de-DE", DAY, 17, "Jan 27"),
            ("fr-FR", DAY, 17, "janv-27"),
            ("es-ES", 46_391.25, 20, "6:00"),
            ("de-DE", 46_391.25, 20, "06:00"),
            ("de-DE", 46_391.25, 21, "06:00:00"),
            ("fi-FI", 46_391.25, 21, "6.00.00"),
            ("el-GR", DAY, 18, "6:00 μμ"),
            ("de-DE", DAY, 18, "6:00 PM"),
            ("de-DE", 0.256, 9, "26%"),
            ("fi-FI", 0.256, 9, "26 %"),
            // Hindistan'da binlikten sonrası ikişer ayrılır.
            ("en-IN", 12_345_678.0, 3, "1,23,45,678"),
            ("en-GB", 12_345_678.0, 3, "12,345,678"),
            // Para birimi: yeri ve eksinin yazılışı.
            ("en-GB", -1234.5, 7, "-£1,234.50"),
            ("en-CA", 1234.5, 7, "$1,234.50"),
            ("de-DE", -1234.5, 7, "-1.234,50 €"),
            ("nl-NL", -1234.5, 7, "€ -1.234,50"),
            ("da-DK", 1234.5, 5, "1.235 kr."),
            ("de-DE", -1234.5, 39, "-1.234,50  "),
            ("en-GB", -1234.5, 37, "-1,235"),
            ("en-GB", 1234.5, 44, " £1,234.50 "),
            ("de-DE", 1234.5, 44, " 1.234,50 € "),
        ] {
            let own = |l| builtin(id, l).into_owned();
            assert_eq!(at(region, v, &own), text, "{region} {id}");
        }
        let written = |code: &'static str| move |_| code.to_owned();
        for (region, code, text) in [
            // Bilgisayarın uzun tarihi ve saati.
            ("en-GB", "[$-F800]dddd, mmmm dd, yyyy", "04 January 2027"),
            (
                "de-DE",
                "[$-F800]dddd, mmmm dd, yyyy",
                "Montag, 4. Januar 2027",
            ),
            (
                "fr-FR",
                "[$-F800]dddd, mmmm dd, yyyy",
                "lundi 4 janvier 2027",
            ),
            (
                "es-ES",
                "[$-F800]dddd, mmmm dd, yyyy",
                "lunes, 4 de enero de 2027",
            ),
            (
                "pl-PL",
                "[$-F800]dddd, mmmm dd, yyyy",
                "poniedziałek, 4 stycznia 2027",
            ),
            ("ja-JP", "[$-F800]dddd, mmmm dd, yyyy", "2027年1月4日"),
            ("de-DE", "[$-F400]h:mm:ss AM/PM", "18:00:00"),
            ("en-AU", "[$-F400]h:mm:ss AM/PM", "6:00:00 PM"),
            // Dosyada yazan sıra kalır; `/` ve ayın adı bölgenindir.
            ("de-DE", "dd/mm/yyyy", "04.01.2027"),
            ("sv-SE", "m/d/yy", "1-4-27"),
            ("it-IT", "d mmmm yyyy", "4 gennaio 2027"),
            ("hu-HU", "yyyy. mmmm", "2027. január"),
            // Biçimin kendi dili bölgeden önce gelir.
            ("de-DE", "[$-409]d mmmm", "4 January"),
            ("de-DE", "[$-40E]d mmmm", "4 január"),
        ] {
            assert_eq!(at(region, DAY, &written(code)), text, "{region} {code}");
        }
        assert_eq!(general(1234.5, Locale::named("de-DE")), "1234,5");
        assert_eq!(general(1234.5, Locale::named("en-GB")), "1234.5");
    }

    /// Aynı dilin başka ülkedeki ya da akraba dilin kendi adları; Windows'unkiler.
    #[test]
    fn names_belong_to_the_region_not_only_to_the_language() {
        for (region, code, text) in [
            ("hr-HR", "d. mmmm yyyy.", "4. siječnja 2027."),
            ("bs-Latn-BA", "dddd, mmmm", "ponedjeljak, januar"),
            ("sr-Latn-RS", "dddd, mmmm", "ponedeljak, januar"),
            ("sr-Cyrl-RS", "dddd, mmmm", "понедељак, јануар"),
            ("nb-NO", "dddd", "mandag"),
            ("nn-NO", "dddd", "måndag"),
            ("de-AT", "mmmm", "Jänner"),
            ("fa-IR", "mmmm", "ژانويه"),
            ("ar-SY", "mmmm", "كانون الثاني"),
            ("ko-KR", "[$-F800]", "2027년 1월 4일 월요일"),
            ("ko-KP", "[$-F800]", "2027년 1월 4일 월요일"),
            ("zh-Hans-HK", "[$-F800]", "2027年1月4日星期一"),
            ("lo-LA", "[$-F800]", "ວັນຈັນ ທີ 4 ມັງກອນ 2027"),
            // Biçimde yazan dil.
            ("tr-TR", "[$-41A]mmmm", "siječanj"),
            ("tr-TR", "[$-81A]mmmm", "januar"),
            ("tr-TR", "[$-C07]mmmm", "Jänner"),
            ("tr-TR", "[$-el-GR]d mmmm", "4 Ιανουαρίου"),
            ("tr-TR", "[$-411]mmmm", "January"),
        ] {
            let got = number(46_391.0, code, Locale::named(region), false).text;
            assert_eq!(got.replace('\u{a0}', " "), text, "{region} {code}");
        }
    }

    /// Kısa adlar bölgeninkidir. Excel sonlarındaki noktayı yalnız biçimde dil yazılıysa bırakır: Fransızca Excel
    /// 2021 aynı belgede 15 numarayla "22-janv-19", `[$-40C]dd-mmm-yy` ile "01-sept.-19" basmıştır.
    #[test]
    fn short_month_names_are_those_of_the_region() {
        const SEPTEMBER: f64 = 46_270.0;
        const MARCH: f64 = 46_100.0;
        for (region, v, code, text) in [
            ("en-US", SEPTEMBER, "d-mmm", "5-Sep"),
            ("en-GB", SEPTEMBER, "d-mmm", "5-Sep"),
            ("en-CA", SEPTEMBER, "d-mmm", "5-Sep"),
            ("en-NZ", SEPTEMBER, "d-mmm", "5-Sept"),
            ("en-ZA", SEPTEMBER, "d-mmm", "5-Sept"),
            ("en-NZ", SEPTEMBER, "[$-1409]d-mmm", "5-Sep"),
            ("de-DE", MARCH, "mmm", "Mrz"),
            ("de-CH", MARCH, "mmm", "Mär"),
            ("sv-FI", MARCH, "mmm", "mars"),
            ("es-PA", SEPTEMBER, "mmm-yy", "sep-26"),
            ("fr-FR", SEPTEMBER, "d mmm yyyy", "5 sept 2026"),
            ("fr-FR", SEPTEMBER, "[$-40C]dd\\-mmm\\-yy;@", "05-sept.-26"),
            ("tr-TR", SEPTEMBER, "[$-40C]d mmm", "5 sept."),
            ("hu-HU", SEPTEMBER, "mmm", "szept"),
            // Noktası kısaltmanın içinde de olan ad olduğu gibi kalır.
            ("th-TH", SEPTEMBER, "mmm", "ก.ย."),
            // Biçimde dil yazıyorsa Excel eski Windows'un adlarını basar.
            ("cs-CZ", MARCH, "mmm", "bře"),
            ("tr-TR", MARCH, "[$-405]mmm", "III"),
            ("pl-PL", MARCH, "ddd", "czw."),
            ("tr-TR", MARCH, "[$-415]ddd", "Cz"),
            ("nb-NO", MARCH, "ddd", "tor."),
            ("es-ES", MARCH, "ddd d mmm", "ju. 19 mar"),
            ("es-PA", MARCH, "ddd d mmm", "jue 19 mar"),
            ("tr-TR", MARCH, "[$-C0A]ddd d mmm", "jue 19 mar"),
        ] {
            let got = number(v, code, Locale::named(region), false).text;
            assert_eq!(got, text, "{region} {code}");
        }
    }

    /// ECMA-376 18.8.30: Japonya, Çin, Tayvan ve Kore'nin kendi numaraları; haftanın günü (`aaa`).
    #[test]
    fn asian_built_in_formats_and_weekdays() {
        const DAY: f64 = 46_391.75;
        for (region, id, text) in [
            ("ja-JP", 27, "R9.1.4"),
            ("ja-JP", 58, "令和9年1月4日"),
            ("ja-JP", 31, "2027年1月4日"),
            ("ja-JP", 34, "2027年1月"),
            ("ja-JP", 56, "1月4日"),
            ("ja-JP", 33, "18時00分00秒"),
            ("zh-CN", 57, "2027年1月"),
            ("zh-CN", 58, "1月4日"),
            ("zh-CN", 32, "18时00分"),
            ("zh-CN", 55, "下午6时00分"),
            ("zh-TW", 28, "116年1月4日"),
            ("zh-TW", 34, "下午06時00分"),
            ("ko-KR", 31, "2027년 01월 04일"),
            ("ko-KR", 57, "2027年 01月 04日"),
        ] {
            let l = Locale::named(region);
            let got = number(DAY, &builtin(id, l), l, false).text;
            assert_eq!(got, text, "{region} {id}");
        }
        for (region, code, text) in [
            ("ja-JP", "yyyy/m/d(aaa)", "2027/1/4(月)"),
            ("ja-JP", "aaaa ddd", "月曜日 Mon"),
            ("zh-CN", "aaaa", "星期一"),
            ("en-US", "[$-411]m/d(aaa)", "1/4(月)"),
            ("en-US", "yyyy/m/d(aaa)", "2027/1/4(Mon)"),
            ("tr-TR", "aaaa", "Pazartesi"),
        ] {
            let got = number(DAY, code, Locale::named(region), false).text;
            assert_eq!(got, text, "{region} {code}");
        }
        assert!(is_date("(aaa)") && !is_date("0 \"aaa\""));
        assert_eq!(en(5.0, "0 a"), "5 a");
    }

    /// Muhasebe biçiminde eksi, bölgenin para biçimindeki yerindedir.
    #[test]
    fn accounting_formats_place_the_minus_like_the_region() {
        for (region, id, text) in [
            ("en-GB", 43, "-*1,234.50 "),
            ("de-DE", 43, "-*1.234,50   "),
            ("nl-NL", 43, " *-1.234,50 "),
            ("nl-NL", 44, " €*-1.234,50 "),
            ("en-IN", 41, " *-1,235 "),
            ("fr-CA", 43, " *(1234,50)  "),
            ("zh-HK", 44, " HK$*(1,234.50)"),
        ] {
            let l = Locale::named(region);
            let s = number(-1234.5, &builtin(id, l), l, false);
            let at = s.fill.map_or(0, |f| f.0);
            let got = format!("{}*{}", &s.text[..at], &s.text[at..]);
            assert_eq!(got.replace('\u{a0}', ""), text, "{region} {id}");
        }
    }

    #[test]
    fn turkish_marks() {
        assert_eq!(tr(1234.5, "#,##0.00"), "1.234,50");
        assert_eq!(tr(1234.5, "#,##0.00\\ [$₺-41F]"), "1.234,50 ₺");
        assert_eq!(tr(46379.0, "dd/mm/yyyy"), "23.12.2026");
        assert_eq!(tr(46379.0, "d mmmm yyyy, dddd"), "23 Aralık 2026, Çarşamba");
        assert_eq!(en(46379.0, "[$-41F]d mmm yyyy"), "23 Ara 2026");
    }

    #[test]
    fn dates_and_times() {
        assert_eq!(en(46379.0, "yyyy-mm-dd"), "2026-12-23");
        assert_eq!(en(46379.75, "d/m/yy h:mm AM/PM"), "23/12/26 6:00 PM");
        assert_eq!(en(0.5, "hh:mm:ss"), "12:00:00");
        assert_eq!(en(1.5, "[h]:mm"), "36:00");
        assert_eq!(en(0.000_694_444, "mm:ss"), "01:00");
        assert_eq!(en(1.0, "yyyy-mm-dd"), "1900-01-01");
        // Excel'in kendi gösterdiği: 0 → 1/0/1900, cumartesi; 1 → pazar.
        assert_eq!(en(0.0, "m/d/yyyy dddd"), "1/0/1900 Saturday");
        assert_eq!(en(1.0, "dddd"), "Sunday");
        assert_eq!(en(60.0, "yyyy-mm-dd"), "1900-02-29");
        assert_eq!(en(61.0, "yyyy-mm-dd"), "1900-03-01");
        assert_eq!(
            number(0.0, "yyyy-mm-dd", Locale::En, true).text,
            "1904-01-01"
        );
        // Tarih olamayacak sayının yerini `#` doldurur; 1904 düzeninde eksi tarih vardır.
        for v in [-1.0, 1e300] {
            let s = number(v, "yyyy-mm-dd", Locale::En, false);
            assert_eq!((s.text.as_str(), s.fill), ("#", Some((0, '#'))));
        }
        assert_eq!(
            number(-1.0, "yyyy-mm-dd", Locale::En, true).text,
            "-1904-01-02"
        );
    }

    #[test]
    fn general_and_precise() {
        assert_eq!(general(0.1 + 0.2, Locale::En), "0.3");
        assert_eq!(general(1.0 / 3.0, Locale::En), "0.333333333");
        assert_eq!(general(1234567.891, Locale::Tr), "1234567,891");
        assert_eq!(general(1.5e12, Locale::En), "1.5E+12");
        assert_eq!(general(-0.00001234, Locale::En), "-0.00001234");
        assert_eq!(general(0.00001, Locale::Tr), "0,00001");
        assert_eq!(general(0.000000001, Locale::En), "0.000000001");
        assert_eq!(general(0.0000000001, Locale::En), "1E-10");
        assert_eq!(general(0.000010123456789, Locale::En), "1.01235E-05");
        let all: Vec<_> = general_choices(-12.345, Locale::En).collect();
        assert_eq!(all[..2], ["-12.345", "-12.345"]);
        assert!(all.ends_with(&["-1.2E+01".into(), "-1E+01".into()]));
        assert_eq!(precise(0.1 + 0.2, Locale::En), "0.3");
        assert_eq!(precise(1.0 / 3.0, Locale::Tr), "0,333333333333333");
        assert_eq!(precise(12_345_678_901.0, Locale::En), "12345678901");
        assert_eq!(precise(-0.00012, Locale::En), "-0.00012");
        assert_eq!(precise(1e300, Locale::En), "1E+300");
    }

    #[test]
    fn iso_dates() {
        assert_eq!(iso(46379.0, "m/d/yyyy", false).unwrap(), "2026-12-23");
        assert_eq!(
            iso(46379.5, "m/d/yyyy h:mm", false).unwrap(),
            "2026-12-23 12:00:00"
        );
        assert_eq!(iso(0.25, "h:mm", false).unwrap(), "06:00:00");
        assert_eq!(iso(1.25, "[h]:mm:ss", false).unwrap(), "30:00:00");
        // Saniyenin kesri kaybolmaz.
        let s = |v: f64, code| iso(v / 86_400.0, code, false).unwrap();
        assert_eq!(s(83.45, "mm:ss.00"), "00:01:23.45");
        assert_eq!(s(9.58, "ss.00"), "00:00:09.58");
        assert_eq!(s(3.0 * 86_400.0 + 0.5, "[ss].0"), "72:00:00.5");
        let now = iso(45000.123456, "m/d/yyyy h:mm", false);
        assert_eq!(now.unwrap(), "2023-03-15 02:57:46.598");
    }

    /// Rastgele biçim ve sayılar panik yaptırmamalı.
    #[test]
    fn garbage_never_panics() {
        let alphabet: Vec<char> = "0#?.,%E+-/@;[]\"\\_*ymdhsAP$<>=1 ğGeB24".chars().collect();
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let values = [
            0.0,
            -0.0,
            1.5,
            -1e-300,
            1e308,
            46379.123,
            -7.0,
            f64::MIN_POSITIVE,
            1e15,
        ];
        for _ in 0..200_000 {
            let len = next() % 12;
            let code: String = (0..len)
                .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
                .collect();
            let v = values[(next() % values.len() as u64) as usize];
            let rules = [Rule::Excel(false), Rule::Excel(true), Rule::LibreOffice];
            number(v, &code, Locale::Tr, rules[(next() % 3) as usize]);
            text("ö", &code);
            iso(v, &code, false);
        }
    }

    #[test]
    fn months_and_years_are_added_like_a_calendar() {
        let day = |year, month, day| {
            crate::Moment {
                year,
                month,
                day,
                hour: 0,
                minute: 0,
                second: 0,
            }
            .serial() as i64
        };
        assert_eq!(later(day(2021, 1, 31), 'm', 1), day(2021, 2, 28));
        assert_eq!(later(day(2021, 1, 3), 'm', 13), day(2022, 2, 3));
        assert_eq!(later(day(2024, 2, 29), 'y', 1), day(2025, 2, 28));
        assert_eq!(later(day(2021, 1, 3), 'd', 40), day(2021, 2, 12));
    }
}
