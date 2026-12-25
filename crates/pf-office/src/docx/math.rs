//! Formüller (OMML), motorun matematik yazımına çevrilir. Belgeden gelen harfler kaçış dizisi
//! (`\u{…}`) olarak yazılır; kod olarak yorumlanamaz.

use std::fmt::Write;

use roxmltree::Node;

use super::body::{Inline, Piece, Writer};
use super::style::{ParaProps, RunProps};
use crate::typeset::{pt, rgb};
use crate::warning::Warning;
use crate::xml::NodeExt;

/// İç içe yapı sınırı; daha derindekilerin yazısı düz yazılır.
const MAX_DEPTH: usize = 12;

/// Cambria Math'in boşluk harfi, em.
const SPACE: f64 = 0.22;
const THIN: f64 = 1.0 / 6.0;
const MEDIUM: f64 = 2.0 / 9.0;
const THICK: f64 = 5.0 / 18.0;

/// Komşuların arasındaki boşluğu belirleyen sınıf (TeXbook, 18. bölüm).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Class {
    Plain,
    Operator,
    Binary,
    Relation,
    Open,
    Close,
    Mark,
    /// Kesir gibi büyük yapılar.
    Inner,
    /// `&`: alt alta satırların hizalandığı yer.
    Align,
    /// Elle konan satır sonu.
    Break,
    /// `#`: ardından gelen denklem numarası satırın sonuna yaslanır.
    Number,
}

/// Yazının formüldeki boyu.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Size {
    Display,
    /// Gösterim kesrinin payı ve paydası.
    Within,
    Text,
    /// Gösterim formülündeki simge: içindeki kesir de simge boyunda kalır.
    Shown,
    Script,
    Tiny,
}

impl Size {
    /// Üst ve alt simgenin boyu.
    fn script(self) -> Size {
        match self {
            Size::Display | Size::Within => Size::Shown,
            Size::Text => Size::Script,
            _ => Size::Tiny,
        }
    }

    /// Kesrin payının ve paydasının boyu.
    fn part(self) -> Size {
        match self {
            Size::Display => Size::Within,
            Size::Within | Size::Text | Size::Shown => Size::Script,
            _ => Size::Tiny,
        }
    }
}

struct Atom {
    code: String,
    class: Class,
    /// Önündeki boşluk harfleri, em.
    gap: f64,
    /// Harf ya da rakam: motor da araya boşluk koymaz.
    letter: bool,
}

/// Yan yana dizilen öğeler.
#[derive(Default)]
struct Row {
    atoms: Vec<Atom>,
    gap: f64,
}

impl Row {
    fn push(&mut self, code: String, class: Class, letter: bool) {
        self.atoms.push(Atom {
            code,
            class,
            gap: std::mem::take(&mut self.gap),
            letter,
        });
    }

    fn extend(&mut self, mut other: Row) {
        if let Some(a) = other.atoms.first_mut() {
            a.gap += std::mem::take(&mut self.gap);
        }
        self.atoms.append(&mut other.atoms);
        self.gap += other.gap;
    }

    fn code(&self, size: Size) -> String {
        // Üst ve alt simge boyunda boşluk bırakılmaz.
        let small = size >= Size::Shown;
        let mut classes: Vec<Class> = self.atoms.iter().map(|a| a.class).collect();
        // İki işlenenin arasında olmayan işleç (eksi işareti gibi) sıradan bir harftir.
        for i in 0..classes.len() {
            if classes[i] != Class::Binary {
                continue;
            }
            let before = i.checked_sub(1).map(|p| classes[p]);
            let after = classes.get(i + 1).copied();
            use Class::*;
            if matches!(
                before,
                None | Some(Operator | Binary | Relation | Open | Mark | Align | Break)
            ) || matches!(after, None | Some(Relation | Close | Mark | Break))
            {
                classes[i] = Plain;
            }
        }
        let mut out = String::new();
        for (i, a) in self.atoms.iter().enumerate() {
            let class = classes[i];
            let before = i.checked_sub(1).map(|p| (classes[p], self.atoms[p].letter));
            let room = match before {
                None => a.gap,
                // Virgülden sonra boşluk harfi varsa kendi boşluğu eklenmez.
                Some((Class::Mark, _)) if a.gap > 0.0 => a.gap,
                Some((b, _)) => a.gap + between(b, class, small),
            };
            if room != 0.0 || before.is_some_and(|b| !b.1 || !a.letter) {
                let _ = write!(out, "#h({room:.4}em)");
            }
            match class {
                Class::Align => out.push('&'),
                Class::Binary => {
                    let _ = write!(out, "class(\"binary\", {})", a.code);
                }
                Class::Relation => {
                    let _ = write!(out, "class(\"relation\", {})", a.code);
                }
                _ => out.push_str(&a.code),
            }
        }
        if self.gap > 0.0 {
            let _ = write!(out, "#h({:.4}em)", self.gap);
        }
        out
    }
}

fn between(a: Class, b: Class, small: bool) -> f64 {
    use Class::*;
    let large = |v: f64| if small { 0.0 } else { v };
    match (a, b) {
        (Align | Break | Number, _) | (_, Align | Break | Number) => 0.0,
        (Mark, _) => large(THIN),
        (Open, _) | (_, Close) => 0.0,
        (Inner, Mark) => large(THIN),
        (_, Mark) | (Relation, Relation) => 0.0,
        (Relation, _) | (_, Relation) => large(THICK),
        (Binary, _) | (_, Binary) => large(MEDIUM),
        (Operator, Open) => 0.0,
        (Operator, _) | (_, Operator) => THIN,
        (Inner, _) | (_, Inner) => large(THIN),
        _ => 0.0,
    }
}

fn class_of(c: char) -> Class {
    match c {
        '(' | '[' | '{' | '⟨' | '⌈' | '⌊' | '⟦' | '⟪' | '⎡' | '⎣' => Class::Open,
        ')' | ']' | '}' | '⟩' | '⌉' | '⌋' | '⟧' | '⟫' | '⎤' | '⎦' => Class::Close,
        ',' | ';' => Class::Mark,
        '+' | '\u{2212}' | '±' | '∓' | '×' | '÷' | '·' | '∗' | '∘' | '•' | '∙' | '⋅' | '⋆'
        | '†' | '‡' | '∧' | '∨' | '∩' | '∪' | '∖' | '≀' | '⊎' | '⊓' | '⊔' | '⋄' => {
            Class::Binary
        }
        '\u{2295}'..='\u{22a1}' | '\u{22c9}'..='\u{22cc}' | '\u{22ce}' | '\u{22cf}' => {
            Class::Binary
        }
        '=' | '<' | '>' | ':' | '∝' | '∈'..='∍' | '∣'..='∦' | '∴'..='∷' | '⟂' | '⊢' | '⊣' => {
            Class::Relation
        }
        '\u{2190}'..='\u{21ff}'
        | '\u{27f0}'..='\u{27ff}'
        | '\u{2900}'..='\u{297f}'
        | '\u{2238}'..='\u{228b}'
        | '\u{228f}'..='\u{2292}'
        | '\u{22a6}'..='\u{22b8}'
        | '\u{22c8}'
        | '\u{22cd}'
        | '\u{22d0}'..='\u{22ed}'
        | '\u{22f2}'..='\u{22ff}'
        | '\u{2a66}'..='\u{2ae0}' => Class::Relation,
        '∏'..='∑' | '∫'..='∳' | '⋀'..='⋃' | '\u{2a00}'..='\u{2a1c}' => Class::Operator,
        _ => Class::Plain,
    }
}

/// Matematik harfinin çeşidi.
#[derive(Clone, Copy, PartialEq)]
struct Look<'a> {
    script: &'a str,
    bold: bool,
    italic: bool,
}

/// Harfin Unicode'daki matematik karşılığı.
fn styled(c: char, look: Look) -> char {
    let Look {
        script,
        bold,
        italic,
    } = look;
    let (block, digits) = match (script, bold, italic) {
        ("script", false, _) => (0x1D49C, None),
        ("script", true, _) => (0x1D4D0, None),
        ("fraktur", false, _) => (0x1D504, None),
        ("fraktur", true, _) => (0x1D56C, None),
        ("double-struck", ..) => (0x1D538, Some(0x1D7D8)),
        ("sans-serif", false, false) => (0x1D5A0, Some(0x1D7E2)),
        ("sans-serif", true, false) => (0x1D5D4, Some(0x1D7EC)),
        ("sans-serif", false, true) => (0x1D608, Some(0x1D7E2)),
        ("sans-serif", true, true) => (0x1D63C, Some(0x1D7EC)),
        ("monospace", ..) => (0x1D670, Some(0x1D7F6)),
        (_, false, false) => return c,
        (_, false, true) => (0x1D434, None),
        (_, true, false) => (0x1D400, Some(0x1D7CE)),
        (_, true, true) => (0x1D468, Some(0x1D7CE)),
    };
    let n = u32::from(c);
    // Bu harfler Unicode'a matematik bölümünden önce girdi.
    let old = match (block, c) {
        (0x1D434, 'h') => 'ℎ',
        (0x1D49C, 'B') => 'ℬ',
        (0x1D49C, 'E') => 'ℰ',
        (0x1D49C, 'F') => 'ℱ',
        (0x1D49C, 'H') => 'ℋ',
        (0x1D49C, 'I') => 'ℐ',
        (0x1D49C, 'L') => 'ℒ',
        (0x1D49C, 'M') => 'ℳ',
        (0x1D49C, 'R') => 'ℛ',
        (0x1D49C, 'e') => 'ℯ',
        (0x1D49C, 'g') => 'ℊ',
        (0x1D49C, 'o') => 'ℴ',
        (0x1D504, 'C') => 'ℭ',
        (0x1D504, 'H') => 'ℌ',
        (0x1D504, 'I') => 'ℑ',
        (0x1D504, 'R') => 'ℜ',
        (0x1D504, 'Z') => 'ℨ',
        (0x1D538, 'C') => 'ℂ',
        (0x1D538, 'H') => 'ℍ',
        (0x1D538, 'N') => 'ℕ',
        (0x1D538, 'P') => 'ℙ',
        (0x1D538, 'Q') => 'ℚ',
        (0x1D538, 'R') => 'ℝ',
        (0x1D538, 'Z') => 'ℤ',
        _ => '\0',
    };
    let greek = match block {
        0x1D434 => Some(0x1D6E2),
        0x1D400 => Some(0x1D6A8),
        0x1D468 => Some(0x1D71C),
        0x1D5D4 => Some(0x1D756),
        0x1D63C => Some(0x1D790),
        _ => None,
    };
    let new = match c {
        _ if old != '\0' => return old,
        'A'..='Z' => Some(block + n - 0x41),
        'a'..='z' => Some(block + 26 + n - 0x61),
        '0'..='9' => digits.map(|d| d + n - 0x30),
        'ı' if block == 0x1D434 => Some(0x1D6A4),
        'ȷ' if block == 0x1D434 => Some(0x1D6A5),
        'Α'..='Ω' => greek.map(|g| g + n - 0x391),
        'α'..='ω' => greek.map(|g| g + 26 + n - 0x3B1),
        '∇' => greek.map(|g| g + 25),
        '∂' => greek.map(|g| g + 51),
        'ϵ' => greek.map(|g| g + 52),
        'ϑ' => greek.map(|g| g + 53),
        'ϰ' => greek.map(|g| g + 54),
        'ϕ' => greek.map(|g| g + 55),
        'ϱ' => greek.map(|g| g + 56),
        'ϖ' => greek.map(|g| g + 57),
        _ => None,
    };
    new.and_then(char::from_u32).unwrap_or(c)
}

/// Boşluk harfinin genişliği, em.
fn blank(c: char) -> Option<f64> {
    Some(match c {
        ' ' | '\u{a0}' | '\t' => SPACE,
        '\u{2002}' | '\u{2000}' => 0.5,
        '\u{2003}' | '\u{2001}' | '\u{3000}' => 1.0,
        '\u{2004}' => 1.0 / 3.0,
        '\u{2005}' => 0.25,
        '\u{2006}' | '\u{2009}' | '\u{202f}' => THIN,
        '\u{205f}' => MEDIUM,
        '\u{2007}' => 0.55,
        '\u{2008}' => 0.2,
        '\u{200a}' => 0.1,
        _ => return None,
    })
}

fn escape(c: char) -> String {
    format!("\\u{{{:x}}}", u32::from(c))
}

fn is_math(n: Node) -> bool {
    n.tag_name()
        .namespace()
        .is_some_and(|ns| ns.ends_with("/math"))
}

/// Yazı parçasının Word biçimi. Formülde aynı adlı bir de matematik biçimi vardır.
pub(crate) fn run_format<'a, 'i>(r: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    r.kids("rPr").find(|n| !is_math(*n))
}

/// Paragrafta formülden başka bir şey yoksa onun hizası. Tek başına duran satır içi formülü de Word
/// gösterim formülü gibi dizer (`bare`: paragrafın numarası da yok).
pub(super) fn display_align<'a>(p: Node<'a, '_>, usual: &'a str, bare: bool) -> Option<&'a str> {
    let mut found = None;
    for c in p.children().filter(Node::is_element) {
        match c.local() {
            "oMathPara" => {
                let own = c.kid("oMathParaPr").and_then(|n| n.val("jc"));
                found = Some(own.unwrap_or(usual));
            }
            "oMath" if bare => found = found.or(Some(usual)),
            "pPr" | "bookmarkStart" | "bookmarkEnd" | "proofErr" => {}
            "r" if !super::body::has_content(c) => {}
            _ => return None,
        }
    }
    found.map(|jc| match jc {
        "left" | "right" => jc,
        _ => "center",
    })
}

/// Formülün durduğu yazı: Word paragrafı ya da çizim yazısı (slayt).
pub(crate) trait Host {
    fn warn(&mut self, w: Warning);
    /// Parçanın formülünkinden farklı rengi ve boyu, `text(…)` ayarı olarak; gizli parçada `None`.
    fn own(&mut self, run: Node) -> Option<String>;
    /// Formüldeki düz yazı.
    fn words(&mut self, run: Node, text: &str) -> String;
}

/// Bir formülün çevrilişi.
struct Maths<'m> {
    host: &'m mut dyn Host,
    /// `m:limLoc` yazılmamışsa integralin ve ötekilerin sınırlarının yeri.
    limits: (bool, bool),
}

/// Formülün satırları: kodu (boş satırda `None`) ve satırın sonuna yaslanan numarası.
pub(crate) type Lines = Vec<(Option<String>, Option<String>)>;

/// `m:oMath` ya da `m:oMathPara`, satır satır. `display`: gösterim formülü.
pub(crate) fn lines(host: &mut dyn Host, n: Node, display: bool, limits: (bool, bool)) -> Lines {
    let own: Vec<Node> = if n.local() == "oMathPara" {
        n.kids("oMath").collect()
    } else {
        vec![n]
    };
    let mut m = Maths { host, limits };
    let size = if display { Size::Display } else { Size::Text };
    let mut lines: Vec<Row> = vec![];
    for o in own {
        let row = m.row(numbered(o).unwrap_or(o), size, 0);
        let mut line = Row::default();
        for a in row.atoms {
            if a.class == Class::Break {
                lines.push(std::mem::take(&mut line));
            } else {
                line.atoms.push(a);
            }
        }
        line.gap = row.gap;
        lines.push(line);
    }
    let put = |row: &Row| {
        let body = row.code(size);
        if display {
            format!("$upright(display({body}))$")
        } else {
            format!("$upright({body})$")
        }
    };
    let whole = |mut line: Row| {
        let number = line.atoms.iter().position(|a| a.class == Class::Number);
        let number = number.map(|at| {
            let mut rest = line.atoms.split_off(at);
            rest.remove(0);
            put(&Row {
                atoms: rest,
                gap: 0.0,
            })
        });
        let seen = number.is_some() || !line.atoms.is_empty();
        (seen.then(|| put(&line)), number)
    };
    lines.into_iter().map(whole).collect()
}

/// Formülün her parçası dizilebiliyor mu.
pub(crate) fn known(n: Node) -> bool {
    struct Probe(bool);
    impl Host for Probe {
        fn warn(&mut self, w: Warning) {
            self.0 &= w != Warning::Equation;
        }
        fn own(&mut self, _: Node) -> Option<String> {
            Some(String::new())
        }
        fn words(&mut self, _: Node, _: &str) -> String {
            String::new()
        }
    }
    let mut probe = Probe(true);
    lines(&mut probe, n, false, (false, false));
    probe.0
}

/// Word paragrafındaki formül.
struct Page<'m, 'a, 'w> {
    w: &'m mut Writer<'a, 'w>,
    base: &'m RunProps,
    pp: &'m ParaProps,
    /// Formülün boyu ve rengi; parçalar farklarını kendileri yazar.
    size: f64,
    color: Option<String>,
}

impl Host for Page<'_, '_, '_> {
    fn warn(&mut self, w: Warning) {
        self.w.warn.add(w);
    }

    fn own(&mut self, run: Node) -> Option<String> {
        let mut r = self.base.clone();
        self.w.run_props(run_format(run), &mut r);
        if r.vanish == Some(true) {
            self.w.warn.add(Warning::HiddenContent);
            return None;
        }
        let mut own = String::new();
        if r.color != self.color {
            let color = r.color.as_deref().and_then(rgb);
            let _ = write!(
                own,
                "fill: {}, ",
                color.as_deref().unwrap_or("rgb(\"#000000\")")
            );
        }
        let size = r.size.unwrap_or(10.0);
        if size != self.size {
            let _ = write!(own, "size: {}, ", pt(size));
        }
        Some(own)
    }

    fn words(&mut self, run: Node, text: &str) -> String {
        let mut r = self.base.clone();
        self.w.run_props(run_format(run), &mut r);
        r.vert = None;
        self.w.text(text, &r, self.pp)
    }
}

impl Writer<'_, '_> {
    /// `m:oMath` ve `m:oMathPara`.
    pub(super) fn equation(&mut self, n: Node, base: &RunProps, pp: &ParaProps, out: &mut Inline) {
        let display = self.math_alone || n.local() == "oMathPara";
        // Satırın boyu ilk yazının boyudur.
        let mut r = base.clone();
        self.run_props(first_format(n), &mut r);
        r.font = Some("Cambria Math".into());
        (r.high, r.east) = (None, None);
        (r.bold, r.italic, r.vert) = (None, None, None);
        (r.caps, r.small_caps, r.underline) = (None, None, None);
        (r.spacing, r.kern, r.vanish) = (None, None, None);
        let name = self.run_name(&r, pp);
        let limits = self.math_limits;
        let mut page = Page {
            size: r.size.unwrap_or(10.0),
            color: r.color.clone(),
            w: self,
            base,
            pp,
        };
        let all = lines(&mut page, n, display, limits);
        let end = self.line_end(&r, pp);
        for (i, line) in all.into_iter().enumerate() {
            if i > 0 {
                out.pieces.push(Piece::Break(end.clone()));
            }
            let code = match line {
                (Some(line), Some(number)) => {
                    format!("#h(1fr)#{name}[{line}]#h(1fr)#{name}[{number}]")
                }
                (Some(line), None) => format!("#{name}[{line}]"),
                _ => continue,
            };
            out.pieces.push(Piece::Code(code));
        }
    }
}

/// Formülün ilk yazısının biçimi.
pub(crate) fn first_format<'a, 'i>(n: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    n.descendants()
        .filter(|c| c.is_element() && matches!(c.local(), "r" | "ctrlPr"))
        .find_map(run_format)
}

/// Numaralı denklem tek satırlık bir satır dizisidir: `E=mc²#(1)`.
fn numbered<'a, 'i>(n: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    let mut kids = n.children().filter(Node::is_element);
    let (Some(only), None) = (kids.next(), kids.next()) else {
        return None;
    };
    if only.local() != "eqArr" {
        return None;
    }
    let mut rows = only.kids("e");
    let (Some(e), None) = (rows.next(), rows.next()) else {
        return None;
    };
    let marked = e
        .kids("r")
        .filter_map(|r| r.kid("t")?.text())
        .any(|t| t.contains('#'));
    marked.then_some(e)
}

impl Maths<'_> {
    fn row(&mut self, n: Node, size: Size, depth: usize) -> Row {
        let mut row = Row::default();
        self.fill(n, &mut row, size, depth);
        row
    }

    fn part(&mut self, n: Node, name: &str, size: Size, depth: usize) -> String {
        match n.kid(name) {
            Some(k) => self.row(k, size, depth + 1).code(size),
            None => String::new(),
        }
    }

    fn fill(&mut self, n: Node, row: &mut Row, size: Size, depth: usize) {
        if depth > MAX_DEPTH {
            self.host.warn(Warning::Equation);
            for t in n
                .descendants()
                .filter(|t| t.is_element() && t.local() == "t")
            {
                for c in t.text().unwrap_or("").chars() {
                    self.letter(c, None, row);
                }
            }
            return;
        }
        let next = depth + 1;
        for c in n.children().filter(Node::is_element) {
            match c.local() {
                "r" => self.run(c, row),
                "f" => self.fraction(c, row, size, next),
                "sSup" | "sSub" | "sSubSup" => {
                    let base = self.part(c, "e", size, depth);
                    let mut code = format!("attach(scripts({base}{})", hold(&base));
                    for (name, at) in [("sup", "t"), ("sub", "b")] {
                        if c.kid(name).is_some() {
                            let _ = write!(code, ", {at}: {}", self.solid(c, name, size, depth));
                        }
                    }
                    row.push(code + ")", Class::Plain, false);
                }
                "sPre" => {
                    let base = self.part(c, "e", size, depth);
                    let code = format!(
                        "attach({base}{}, tl: {}, bl: {})",
                        hold(&base),
                        self.solid(c, "sup", size, depth),
                        self.solid(c, "sub", size, depth)
                    );
                    row.push(code, Class::Plain, false);
                }
                "nary" => self.operator(c, row, size, depth),
                "func" => {
                    let name = self.part(c, "fName", size, depth);
                    if !name.is_empty() {
                        row.push(format!("op({name})"), Class::Operator, false);
                    }
                    if let Some(e) = c.kid("e") {
                        let e = self.row(e, size, next);
                        row.extend(e);
                    }
                }
                "limLow" | "limUpp" => {
                    let base = self.part(c, "e", size, depth);
                    let at = if c.local() == "limLow" { "b" } else { "t" };
                    let code = format!(
                        "attach(limits({base}{}), {at}: {})",
                        hold(&base),
                        self.solid(c, "lim", size, depth)
                    );
                    row.push(code, Class::Operator, false);
                }
                "rad" => {
                    let e = self.solid_at(c, "e", size, depth);
                    let props = c.kid("radPr");
                    let bare = props.and_then(|p| p.flag("degHide")) == Some(true);
                    let deg = self.part(c, "deg", Size::Tiny, depth);
                    let code = if bare || deg.is_empty() {
                        format!("sqrt({e})")
                    } else {
                        format!("root({deg}, {e})")
                    };
                    row.push(code, Class::Plain, false);
                }
                "d" => self.fence(c, row, size, depth),
                "m" => self.matrix(c, row, depth),
                "eqArr" => self.stack(c, row, depth),
                "acc" => {
                    let e = self.solid_at(c, "e", size, depth);
                    let mark = mark_of(c, "accPr", '\u{302}');
                    let code = match mark {
                        '\u{305}' | '\u{304}' | '¯' => format!("overline({e})"),
                        '\u{332}' => format!("underline({e})"),
                        // Tek harfin üstündeki işaret kendi boyunda kalır, yazıya göre uzamaz.
                        _ if letters(c) < 2 => {
                            format!("accent({e}, \"{}\", size: #0%)", escape(mark))
                        }
                        _ => format!("accent({e}, \"{}\")", escape(mark)),
                    };
                    row.push(code, Class::Plain, false);
                }
                "bar" => {
                    let e = self.solid_at(c, "e", size, depth);
                    let top = c.kid("barPr").and_then(|p| p.val("pos")) == Some("top");
                    let name = if top { "overline" } else { "underline" };
                    row.push(format!("{name}({e})"), Class::Plain, false);
                }
                "groupChr" => {
                    let e = self.solid_at(c, "e", size, depth);
                    let top = c.kid("groupChrPr").and_then(|p| p.val("pos")) == Some("top");
                    let mark = mark_of(c, "groupChrPr", '\u{23df}');
                    let name = match mark {
                        '\u{23de}' => "overbrace",
                        '\u{23df}' => "underbrace",
                        '\u{23b4}' => "overbracket",
                        '\u{23b5}' => "underbracket",
                        '\u{23dc}' => "overparen",
                        '\u{23dd}' => "underparen",
                        _ => "",
                    };
                    let code = if name.is_empty() {
                        let at = if top { "t" } else { "b" };
                        format!("attach(limits({e}), {at}: stretch({}))", escape(mark))
                    } else {
                        format!("{name}({e})")
                    };
                    row.push(code, Class::Plain, false);
                }
                "borderBox" => {
                    let e = self.part(c, "e", size, depth);
                    let props = c.kid("borderBoxPr");
                    let hide = |k: &str| props.and_then(|p| p.flag(k)) == Some(true);
                    let side = |k: &str| if hide(k) { "none" } else { "0.5pt" };
                    let code = format!(
                        "#box(stroke: (top: {}, bottom: {}, left: {}, right: {}), inset: 2pt, outset: (y: 2pt), $upright({e})$)",
                        side("hideTop"),
                        side("hideBot"),
                        side("hideLeft"),
                        side("hideRight")
                    );
                    row.push(code, Class::Plain, false);
                }
                "phant" => {
                    let e = self.part(c, "e", size, depth);
                    let shown = c.kid("phantPr").and_then(|p| p.flag("show")) != Some(false);
                    if shown {
                        if let Some(e) = c.kid("e") {
                            let e = self.row(e, size, next);
                            row.extend(e);
                        }
                    } else {
                        row.push(format!("#hide($upright({e})$)"), Class::Plain, false);
                    }
                }
                "box" => {
                    if let Some(e) = c.kid("e") {
                        let e = self.row(e, size, next);
                        row.extend(e);
                    }
                }
                "ins" | "moveTo" | "smartTag" | "customXml" | "sdtContent" | "hyperlink"
                | "oMath" | "e" => self.fill(c, row, size, next),
                "sdt" => {
                    if let Some(x) = c.kid("sdtContent") {
                        self.fill(x, row, size, next);
                    }
                }
                "del" | "moveFrom" => self.host.warn(Warning::TrackedChanges),
                "bookmarkStart" | "bookmarkEnd" | "proofErr" => {}
                k if k.ends_with("Pr") => {}
                _ => self.host.warn(Warning::Equation),
            }
        }
    }

    /// Bağımsız değişken yeri boş kalamaz.
    fn solid(&mut self, n: Node, name: &str, size: Size, depth: usize) -> String {
        self.solid_at(n, name, size.script(), depth)
    }

    fn solid_at(&mut self, n: Node, name: &str, size: Size, depth: usize) -> String {
        let code = self.part(n, name, size, depth);
        if code.is_empty() {
            "#[]".into()
        } else {
            code
        }
    }

    fn run(&mut self, n: Node, row: &mut Row) {
        // Rengi ya da boyu formülünkinden farklı parça.
        let Some(own) = self.host.own(n) else {
            return;
        };
        let props = n.kids("rPr").find(|k| is_math(*k));
        let get = |k: &str| props.and_then(|p| p.val(k));
        let plain = props.and_then(|p| p.flag("nor")) == Some(true);
        let style = if plain {
            "p"
        } else {
            get("sty").unwrap_or("i")
        };
        let look = Look {
            script: get("scr").unwrap_or("roman"),
            bold: matches!(style, "b" | "bi"),
            italic: matches!(style, "i" | "bi"),
        };
        if props.and_then(|p| p.flag("aln")) == Some(true) {
            row.push(String::new(), Class::Align, false);
        }
        let own = (!own.is_empty()).then_some(own.as_str());
        for c in n.children().filter(Node::is_element) {
            match c.local() {
                "t" => {
                    let text = c.text().unwrap_or("");
                    if plain && text.chars().any(char::is_alphabetic) {
                        let code = self.host.words(n, text);
                        row.push(code, Class::Plain, false);
                        continue;
                    }
                    for c in text.chars() {
                        self.letter(styled(c, look), own, row);
                    }
                }
                "br" | "cr" => row.push(String::new(), Class::Break, false),
                "tab" => row.gap += SPACE,
                "rPr" | "lastRenderedPageBreak" => {}
                _ => self.host.warn(Warning::Equation),
            }
        }
    }

    fn letter(&mut self, c: char, own: Option<&str>, row: &mut Row) {
        if let Some(w) = blank(c) {
            row.gap += w;
            return;
        }
        // Word klavyedeki işaretleri matematikteki karşılıklarıyla çizer.
        let c = match c {
            '-' => '\u{2212}',
            '*' => '∗',
            '\'' => '′',
            '\n' | '\r' => return,
            '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{feff}' => return,
            c if c.is_control() => return,
            c => c,
        };
        if c == '#' {
            row.push(escape(c), Class::Number, false);
            return;
        }
        if c == '&' {
            row.push(String::new(), Class::Align, false);
            return;
        }
        let code = match own {
            Some(own) => format!("#text({own}$upright({})$)", escape(c)),
            None => escape(c),
        };
        row.push(code, class_of(c), c.is_alphanumeric());
    }

    fn fraction(&mut self, c: Node, row: &mut Row, size: Size, depth: usize) {
        let kind = c.kid("fPr").and_then(|p| p.val("type")).unwrap_or("bar");
        if kind == "lin" {
            for (i, k) in ["num", "den"].into_iter().enumerate() {
                if i > 0 {
                    self.letter('/', None, row);
                }
                if let Some(k) = c.kid(k) {
                    let k = self.row(k, size, depth);
                    row.extend(k);
                }
            }
            return;
        }
        let mut part = |name: &str| {
            let code = self.solid_at(c, name, size.part(), depth);
            // Motor simgedeki kesrin payını bir boy daha küçültürdü.
            if size == Size::Shown {
                format!("script({code})")
            } else {
                code
            }
        };
        let (num, den) = (part("num"), part("den"));
        let code = match kind {
            "noBar" => format!("vec(delim: #none, gap: #0.2em, {num}, {den})"),
            "skw" => format!("frac(style: \"skewed\", {num}, {den})"),
            _ => format!("frac({num}, {den})"),
        };
        row.push(code, Class::Inner, false);
    }

    fn operator(&mut self, c: Node, row: &mut Row, size: Size, depth: usize) {
        let props = c.kid("naryPr");
        let mark = mark_of(c, "naryPr", '∫');
        let integral = matches!(mark, '∫'..='∳' | '\u{2a0b}'..='\u{2a1c}');
        let under = match props.and_then(|p| p.val("limLoc")) {
            Some(l) => l == "undOvr",
            None if integral => self.limits.0,
            None => self.limits.1,
        };
        let place = if under { "limits" } else { "scripts" };
        let tail = if under { ", inline: #false" } else { "" };
        let mut code = format!("attach({place}(class(\"large\", {}){tail})", escape(mark));
        for (name, hide, at) in [("sup", "supHide", "t"), ("sub", "subHide", "b")] {
            if props.and_then(|p| p.flag(hide)) == Some(true) {
                continue;
            }
            let part = self.part(c, name, size.script(), depth);
            if !part.is_empty() {
                let _ = write!(code, ", {at}: {part}");
            }
        }
        row.push(code + ")", Class::Operator, false);
        if let Some(e) = c.kid("e") {
            let e = self.row(e, size, depth + 1);
            row.extend(e);
        }
    }

    fn fence(&mut self, c: Node, row: &mut Row, size: Size, depth: usize) {
        let props = c.kid("dPr");
        let get = |k: &str, usual: char| match props.and_then(|p| p.kid(k)) {
            Some(n) => n.attr("val").unwrap_or("").chars().next(),
            None => Some(usual),
        };
        let (open, close) = (get("begChr", '('), get("endChr", ')'));
        let between = get("sepChr", '|');
        let mut code = String::from("lr(");
        if let Some(o) = open {
            let _ = write!(code, "class(\"opening\", {})", escape(o));
        }
        for (i, e) in c.kids("e").enumerate() {
            if let Some(s) = between.filter(|_| i > 0) {
                let _ = write!(code, "#h(0em)mid({})#h(0em)", escape(s));
            }
            code += &self.row(e, size, depth + 1).code(size);
        }
        if let Some(o) = close {
            let _ = write!(code, "class(\"closing\", {})", escape(o));
        }
        code.push(')');
        row.push(code, Class::Plain, false);
    }

    fn matrix(&mut self, c: Node, row: &mut Row, depth: usize) {
        let mut align = "center";
        let jc = c
            .kid("mPr")
            .and_then(|p| p.kid("mcs")?.kid("mc")?.kid("mcPr")?.val("mcJc"));
        if let Some(jc @ ("left" | "right")) = jc {
            align = jc;
        }
        let rows: Vec<String> = c
            .kids("mr")
            .map(|r| {
                let cells: Vec<String> = r.kids("e").map(|e| self.cell(e, depth + 1)).collect();
                cells.join(", ")
            })
            .collect();
        if rows.iter().all(String::is_empty) {
            return;
        }
        let code = format!(
            "mat(delim: #none, align: #{align}, column-gap: #1em, row-gap: #0.2em, {})",
            rows.join("; ")
        );
        row.push(code, Class::Inner, false);
    }

    fn cell(&mut self, e: Node, depth: usize) -> String {
        let code = self.row(e, Size::Text, depth).code(Size::Text);
        if code.is_empty() {
            "#[]".into()
        } else {
            format!("inline({code})")
        }
    }

    /// Alt alta satırlar.
    fn stack(&mut self, c: Node, row: &mut Row, depth: usize) {
        let rows: Vec<String> = c.kids("e").map(|e| self.cell(e, depth + 1)).collect();
        if rows.is_empty() {
            return;
        }
        let code = format!(
            "mat(delim: #none, align: #left, row-gap: #0.2em, {})",
            rows.join("; ")
        );
        row.push(code, Class::Inner, false);
    }
}

/// İçindeki görünen harflerin sayısı.
fn letters(n: Node) -> usize {
    let texts = n
        .descendants()
        .filter(|t| t.is_element() && t.local() == "t");
    let all = texts.filter_map(|t| t.text()).flat_map(str::chars);
    all.filter(|c| blank(*c).is_none()).count()
}

/// Boş tabanın yerini tutan içerik.
fn hold(code: &str) -> &'static str {
    if code.is_empty() {
        "#[]"
    } else {
        ""
    }
}

fn mark_of(n: Node, props: &str, usual: char) -> char {
    n.kid(props)
        .and_then(|p| p.val("chr"))
        .and_then(|v| v.chars().next())
        .unwrap_or(usual)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_get_their_math_shape() {
        let look = |script, bold, italic| Look {
            script,
            bold,
            italic,
        };
        assert_eq!(styled('d', look("roman", false, true)), '𝑑');
        assert_eq!(styled('h', look("roman", false, true)), 'ℎ');
        assert_eq!(styled('Δ', look("roman", false, true)), '𝛥');
        assert_eq!(styled('φ', look("roman", true, true)), '𝝋');
        assert_eq!(styled('R', look("double-struck", false, true)), 'ℝ');
        assert_eq!(styled('7', look("roman", true, false)), '𝟕');
        assert_eq!(styled('x', look("roman", false, false)), 'x');
        assert_eq!(styled('ş', look("roman", false, true)), 'ş');
    }
}
