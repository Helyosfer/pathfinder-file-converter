//! Koşullu biçimlerin formülleri. Yalnız dosyada kayıtlı değerler okunur; anlaşılmayan formül
//! `None` verir ve kural uygulanmaz.

use std::cell::Cell as Count;
use std::collections::HashMap;

use super::numfmt::{civil, later};
use super::{address, Area, Sheet, Value};
use crate::drawing::Lookup;
use crate::xml::real;

/// Bir sayfada hesaplanacak en çok işlem; dev alanlara dev formüller donma yaratmasın.
const BUDGET: u64 = 20_000_000;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum V {
    Num(f64),
    Text(String),
    Bool(bool),
    Empty,
    Error,
}

/// Formülün okuduğu yer.
pub(crate) struct Ground<'a> {
    pub sheet: &'a Sheet,
    /// Sayfanın adı; bu adla anılan adres de bu sayfadadır.
    pub name: &'a str,
    /// Tanımlı adlar (büyük harfle) ve gösterdikleri.
    pub names: Option<&'a HashMap<String, String>>,
    /// Başka sayfanın hücreleri.
    pub cells: Option<Lookup<'a>>,
    /// Şimdi, Excel'in tarih sayısıyla.
    pub now: Option<f64>,
    pub(super) left: Count<u64>,
}

impl<'a> Ground<'a> {
    pub fn new(sheet: &'a Sheet) -> Self {
        Ground {
            sheet,
            name: "",
            names: None,
            cells: None,
            now: None,
            left: Count::new(BUDGET),
        }
    }

    /// Yapılabilecek işlem kaldı mı.
    pub(super) fn spend(&self, n: u64) -> bool {
        self.left.set(self.left.get().saturating_sub(n));
        self.left.get() > 0
    }

    pub(super) fn value(&self, row: u32, col: u32) -> V {
        self.sheet
            .row(row)
            .and_then(|r| {
                let i = r.cells.binary_search_by_key(&col, |c| c.col).ok()?;
                Some(from_value(&r.cells[i].value))
            })
            .unwrap_or(V::Empty)
    }

    /// `at` hücresi için değer. Göreli adresler `base` hücresine göre yazılmıştır.
    pub(super) fn eval(&self, f: &str, base: (u32, u32), at: (u32, u32)) -> Option<V> {
        self.nested(f, base, at, 0)
    }

    fn nested(&self, f: &str, base: (u32, u32), at: (u32, u32), depth: u32) -> Option<V> {
        if !self.spend(f.len() as u64 + 1) || f.len() > 4000 {
            return None;
        }
        let mut p = Parser {
            j: self,
            s: f.trim_start_matches('=').as_bytes(),
            i: 0,
            shift: (
                i64::from(at.0) - i64::from(base.0),
                i64::from(at.1) - i64::from(base.1),
            ),
            at,
            depth,
        };
        let v = p.compare()?;
        p.space();
        (p.i == p.s.len()).then_some(v)
    }
}

/// Alandaki dolu hücreler.
pub(super) fn each(sheet: &Sheet, a: &Area, mut f: impl FnMut(&Value)) {
    let from = sheet.rows.partition_point(|r| r.index < a.top);
    for r in sheet.rows[from..]
        .iter()
        .take_while(|r| r.index <= a.bottom)
    {
        for c in r
            .cells
            .iter()
            .filter(|c| (a.left..=a.right).contains(&c.col))
        {
            f(&c.value);
        }
    }
}

pub(super) fn from_value(v: &Value) -> V {
    match v {
        Value::Empty => V::Empty,
        Value::Bool(b) => V::Bool(*b),
        Value::Error(_) => V::Error,
        Value::Text(s) => V::Text(s.text.clone()),
        Value::Number(n) => V::Num(*n),
    }
}

pub(super) fn show(v: &V) -> String {
    match v {
        V::Num(n) => n.to_string(),
        V::Text(s) => s.clone(),
        V::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        V::Empty | V::Error => String::new(),
    }
}

pub(super) fn number(v: &V) -> Option<f64> {
    match v {
        V::Num(n) => Some(*n),
        V::Bool(b) => Some(f64::from(u8::from(*b))),
        V::Empty => Some(0.0),
        V::Text(s) => real(s),
        V::Error => None,
    }
}

pub(super) fn truth(v: &V) -> Option<bool> {
    match v {
        V::Bool(b) => Some(*b),
        V::Num(n) => Some(*n != 0.0),
        V::Empty | V::Error => Some(false),
        V::Text(_) => Some(false),
    }
}

pub(super) fn same(a: &V, b: &V) -> Option<bool> {
    Some(match (a, b) {
        (V::Empty, V::Text(t)) | (V::Text(t), V::Empty) => t.is_empty(),
        (V::Empty, V::Num(n)) | (V::Num(n), V::Empty) => *n == 0.0,
        (V::Text(a), V::Text(b)) => a.to_lowercase() == b.to_lowercase(),
        (a, b) => a == b,
    })
}

/// Excel sırası: sayı < yazı < mantıksal.
pub(super) fn compare(a: &V, b: &V) -> std::cmp::Ordering {
    let rank = |v: &V| match v {
        V::Num(_) | V::Empty | V::Error => 0,
        V::Text(_) => 1,
        V::Bool(_) => 2,
    };
    match (a, b) {
        (V::Text(a), V::Text(b)) => a.to_lowercase().cmp(&b.to_lowercase()),
        (V::Text(a), V::Empty) => a.as_str().cmp(""),
        (V::Empty, V::Text(b)) => "".cmp(b.as_str()),
        (a, b) if rank(a) == rank(b) => number(a)
            .unwrap_or(0.0)
            .total_cmp(&number(b).unwrap_or(0.0)),
        (a, b) => rank(a).cmp(&rank(b)),
    }
}

/// `*` ve `?` içeren kalıp; ikisi de küçük harflidir.
fn matches(pattern: &[char], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(c) if *c == '?' || *c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((s, from)) => {
                    star = Some((s, from + 1));
                    (p, t) = (s + 1, from + 1);
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// `COUNTIF` ölçütü: `">5"`, `"<>x"`, `"a*"` ya da değerin kendisi.
fn meets(v: &V, want: &V) -> bool {
    use std::cmp::Ordering::{Greater, Less};
    let V::Text(t) = want else {
        return *v != V::Empty && same(v, want) == Some(true);
    };
    let (op, rest) = ["<>", "<=", ">=", "=", "<", ">"]
        .into_iter()
        .find_map(|o| Some((o, t.strip_prefix(o)?)))
        .unwrap_or(("=", t));
    let want = real(rest).map_or(V::Text(rest.to_owned()), V::Num);
    let equal = match (v, &want) {
        (V::Text(a), V::Text(p)) => matches(
            &p.to_lowercase().chars().collect::<Vec<_>>(),
            &a.to_lowercase().chars().collect::<Vec<_>>(),
        ),
        (V::Text(a), V::Num(n)) => real(a) == Some(*n),
        _ => same(v, &want) == Some(true),
    };
    // Büyüklük yalnız aynı türden değerlerde karşılaştırılır.
    let kin = matches!(
        (v, &want),
        (V::Num(_), V::Num(_)) | (V::Text(_), V::Text(_))
    );
    match op {
        "=" => equal,
        "<>" => !equal,
        "<" => kin && compare(v, &want) == Less,
        ">" => kin && compare(v, &want) == Greater,
        "<=" => kin && compare(v, &want) != Greater,
        _ => kin && compare(v, &want) != Less,
    }
}

enum Arg {
    One(V),
    Range(Vec<V>, Area),
}

struct Parser<'j, 'a, 's> {
    j: &'j Ground<'a>,
    s: &'s [u8],
    i: usize,
    shift: (i64, i64),
    at: (u32, u32),
    depth: u32,
}

impl Parser<'_, '_, '_> {
    fn space(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }

    fn eat(&mut self, t: &str) -> bool {
        self.space();
        let yes = self.s[self.i..].starts_with(t.as_bytes());
        if yes {
            self.i += t.len();
        }
        yes
    }

    fn compare(&mut self) -> Option<V> {
        self.depth += 1;
        if self.depth > 40 {
            return None;
        }
        let mut a = self.join()?;
        loop {
            let op = ["<>", "<=", ">=", "=", "<", ">"]
                .into_iter()
                .find(|o| self.eat(o));
            let Some(op) = op else { break };
            let b = self.join()?;
            if a == V::Error || b == V::Error {
                a = V::Error;
                continue;
            }
            use std::cmp::Ordering::{Greater, Less};
            let c = compare(&a, &b);
            a = V::Bool(match op {
                "=" => same(&a, &b)?,
                "<>" => !same(&a, &b)?,
                "<" => c == Less,
                ">" => c == Greater,
                "<=" => c != Greater,
                _ => c != Less,
            });
        }
        self.depth -= 1;
        Some(a)
    }

    fn join(&mut self) -> Option<V> {
        let mut a = self.sum()?;
        while self.eat("&") {
            a = V::Text(show(&a) + &show(&self.sum()?));
        }
        Some(a)
    }

    fn sum(&mut self) -> Option<V> {
        let mut a = self.product()?;
        loop {
            let k = if self.eat("+") {
                1.0
            } else if self.eat("-") {
                -1.0
            } else {
                return Some(a);
            };
            let b = self.product()?;
            a = match (number(&a), number(&b)) {
                (Some(x), Some(y)) => V::Num(x + k * y),
                _ => V::Error,
            };
        }
    }

    fn product(&mut self) -> Option<V> {
        let mut a = self.power()?;
        loop {
            let div = if self.eat("*") {
                false
            } else if self.eat("/") {
                true
            } else {
                return Some(a);
            };
            let b = self.power()?;
            a = match (number(&a), number(&b)) {
                (Some(_), Some(0.0)) if div => V::Error,
                (Some(x), Some(y)) => V::Num(if div { x / y } else { x * y }),
                _ => V::Error,
            };
        }
    }

    fn power(&mut self) -> Option<V> {
        let mut a = self.unary()?;
        while self.eat("^") {
            let b = self.unary()?;
            a = match (number(&a), number(&b)) {
                (Some(x), Some(y)) if x.powf(y).is_finite() => V::Num(x.powf(y)),
                _ => V::Error,
            };
        }
        Some(a)
    }

    fn unary(&mut self) -> Option<V> {
        let mut minus = false;
        loop {
            if self.eat("-") {
                minus = !minus;
            } else if !self.eat("+") {
                break;
            }
        }
        let mut v = self.atom()?;
        while self.eat("%") {
            v = number(&v).map_or(V::Error, |n| V::Num(n / 100.0));
        }
        Some(if minus {
            number(&v).map_or(V::Error, |n| V::Num(-n))
        } else {
            v
        })
    }

    fn atom(&mut self) -> Option<V> {
        self.space();
        let c = *self.s.get(self.i)?;
        if c == b'(' {
            self.i += 1;
            let v = self.compare()?;
            return self.eat(")").then_some(v);
        }
        if c == b'"' {
            return self.quoted(b'"').map(V::Text);
        }
        if c == b'#' {
            return None;
        }
        if c.is_ascii_digit() || c == b'.' {
            let from = self.i;
            while self.s.get(self.i).is_some_and(|c| {
                c.is_ascii_digit()
                    || *c == b'.'
                    || matches!(c, b'E' | b'e')
                    || matches!(c, b'-' | b'+') && matches!(self.s[self.i - 1], b'E' | b'e')
            }) {
                self.i += 1;
            }
            return real(std::str::from_utf8(&self.s[from..self.i]).ok()?).map(V::Num);
        }
        if let Some((sheet, a)) = self.place() {
            // Tek hücre; alan yalnız işlevlerin içinde anlamlıdır.
            return ((a.top, a.left) == (a.bottom, a.right))
                .then(|| self.read(sheet.as_deref(), a))?
                .map(|mut v| v.pop().unwrap_or(V::Empty));
        }
        let word = self.word()?;
        if self.s.get(self.i) == Some(&b'(') {
            self.i += 1;
            return self.call(&word.to_uppercase());
        }
        let word = word.to_uppercase();
        match word.as_str() {
            "TRUE" => return Some(V::Bool(true)),
            "FALSE" => return Some(V::Bool(false)),
            _ => {}
        }
        let f = self.j.names?.get(&word)?;
        self.j.nested(f, self.at, self.at, self.depth)
    }

    /// Tırnak içindeki yazı; tırnağın kendisi iki kez yazılır.
    fn quoted(&mut self, mark: u8) -> Option<String> {
        let mut out = vec![];
        self.i += 1;
        loop {
            let c = *self.s.get(self.i)?;
            self.i += 1;
            if c == mark {
                if self.s.get(self.i) != Some(&mark) {
                    return String::from_utf8(out).ok();
                }
                self.i += 1;
            }
            out.push(c);
        }
    }

    fn word(&mut self) -> Option<String> {
        let from = self.i;
        while self.s.get(self.i).is_some_and(|c| {
            c.is_ascii_alphanumeric() || matches!(c, b'$' | b'_' | b'.') || *c >= 0x80
        }) {
            self.i += 1;
        }
        (self.i > from).then(|| String::from_utf8_lossy(&self.s[from..self.i]).into_owned())
    }

    /// Hücre ya da alan adresi, varsa sayfasıyla (`'Ocak 2024'!$A$1:B9`). Adres değilse okunan
    /// yer değişmez.
    fn place(&mut self) -> Option<(Option<String>, Area)> {
        self.space();
        let from = self.i;
        let found = self.address();
        if found.is_none() {
            self.i = from;
        }
        found
    }

    fn address(&mut self) -> Option<(Option<String>, Area)> {
        let mut sheet = None;
        let mut w = if self.s.get(self.i) == Some(&b'\'') {
            self.quoted(b'\'')?
        } else {
            self.word()?
        };
        if self.s.get(self.i) == Some(&b'!') {
            self.i += 1;
            sheet = Some(std::mem::take(&mut w)).filter(|s| s != self.j.name);
            w = self.word()?;
        }
        let (r0, c0) = self.cell(&w)?;
        let (r1, c1) = if self.s.get(self.i) == Some(&b':') {
            self.i += 1;
            let w = self.word()?;
            self.cell(&w)?
        } else {
            (r0, c0)
        };
        // `LOG10(` bir işlevdir.
        (self.s.get(self.i) != Some(&b'(')).then_some((
            sheet,
            Area {
                top: r0.min(r1),
                bottom: r0.max(r1),
                left: c0.min(c1),
                right: c0.max(c1),
            },
        ))
    }

    /// `$` taşımayan adres, kuralın hücresiyle birlikte kayar.
    fn cell(&self, w: &str) -> Option<(u32, u32)> {
        let (r, c) = address(w)?;
        let fixed_col = w.starts_with('$');
        let fixed_row = w.trim_start_matches('$').contains('$');
        let r = i64::from(r) + if fixed_row { 0 } else { self.shift.0 };
        let c = i64::from(c) + if fixed_col { 0 } else { self.shift.1 };
        Some((u32::try_from(r).ok()?, u32::try_from(c).ok()?))
    }

    /// Alandaki değerler; tek hücre boşsa `Empty`.
    fn read(&self, sheet: Option<&str>, a: Area) -> Option<Vec<V>> {
        let single = (a.top, a.left) == (a.bottom, a.right);
        let Some(sheet) = sheet else {
            if single {
                return Some(vec![self.j.value(a.top, a.left)]);
            }
            let n = u64::from(a.bottom - a.top + 1).min(self.j.sheet.rows.len() as u64);
            if !self.j.spend(n * 4) {
                return None;
            }
            let mut out = vec![];
            each(self.j.sheet, &a, |v| out.push(from_value(v)));
            return Some(out);
        };
        let col = |mut c: u32| {
            let mut out = vec![];
            loop {
                out.insert(0, char::from(b'A' + (c % 26) as u8));
                if c < 26 {
                    return out.into_iter().collect::<String>();
                }
                c = c / 26 - 1;
            }
        };
        let name = format!(
            "'{}'!{}{}:{}{}",
            sheet.replace('\'', "''"),
            col(a.left),
            a.top + 1,
            col(a.right),
            a.bottom + 1
        );
        let list = (self.j.cells?)(&name);
        if !self.j.spend(list.len() as u64 * 4 + 50) {
            return None;
        }
        let list: Vec<V> = list
            .into_iter()
            .map(|(_, t)| real(&t).map_or(V::Text(t), V::Num))
            .collect();
        Some(if single && list.is_empty() {
            vec![V::Empty]
        } else {
            list
        })
    }

    fn arg(&mut self) -> Option<Arg> {
        let from = self.i;
        if let Some((sheet, a)) = self.place() {
            self.space();
            if matches!(self.s.get(self.i), Some(b',' | b';' | b')')) {
                let v = self.read(sheet.as_deref(), a)?;
                return Some(Arg::Range(v, a));
            }
        }
        self.i = from;
        self.compare().map(Arg::One)
    }

    fn call(&mut self, name: &str) -> Option<V> {
        let mut args = vec![];
        if !self.eat(")") {
            loop {
                args.push(self.arg()?);
                if self.eat(")") {
                    break;
                }
                if !(self.eat(",") || self.eat(";")) {
                    return None;
                }
            }
        }
        apply(name, &args, self.j.now, self.at)
    }
}

/// İşlevin değeri; bilinmeyen işlev `None`.
fn apply(name: &str, args: &[Arg], now: Option<f64>, at: (u32, u32)) -> Option<V> {
    let flat: Vec<&V> = args
        .iter()
        .flat_map(|a| match a {
            Arg::One(v) => std::slice::from_ref(v).iter(),
            Arg::Range(v, _) => v.iter(),
        })
        .collect();
    let one = |i: usize| match args.get(i)? {
        Arg::One(v) => Some(v.clone()),
        Arg::Range(v, a) => {
            ((a.top, a.left) == (a.bottom, a.right)).then(|| v.first().cloned().unwrap_or(V::Empty))
        }
    };
    // Hatalı girdiyle hesap hatadır; sınayan işlevler kendileri bakar.
    let tests = name.starts_with("IS") || name.starts_with("IF") || name.starts_with("COUNT");
    if !tests && flat.iter().any(|v| **v == V::Error) {
        return Some(V::Error);
    }
    let nums = || {
        flat.iter()
            .filter_map(|v| if let V::Num(n) = v { Some(*n) } else { None })
    };
    macro_rules! num {
        ($i:expr) => {
            match number(&one($i)?) {
                Some(v) => v,
                None => return Some(V::Error),
            }
        };
        ($i:expr, $auto:expr) => {
            if args.len() > $i {
                num!($i)
            } else {
                $auto
            }
        };
    }
    let text = |i: usize| one(i).map(|v| show(&v));
    // Tarih sayısının günü; aralık dışı tarih hatadır.
    macro_rules! day {
        ($i:expr) => {
            match num!($i) {
                v if (0.0..2_958_466.0).contains(&v) => v.floor() as i64,
                _ => return Some(V::Error),
            }
        };
    }
    let area = |i: usize| match args.get(i) {
        Some(Arg::Range(_, a)) => Some(*a),
        _ => None,
    };
    let round = |v: f64, digits: f64, how: fn(f64) -> f64| {
        let k = 10f64.powf(digits.clamp(-15.0, 15.0).trunc());
        V::Num(how(v * k) / k)
    };
    let away = |v: f64| if v < 0.0 { v.floor() } else { v.ceil() };
    Some(match name {
        "AND" | "OR" | "XOR" => {
            let t = flat
                .iter()
                .filter(|v| ***v != V::Empty)
                .map(|v| truth(v))
                .collect::<Option<Vec<_>>>()?;
            V::Bool(match name {
                "AND" => t.iter().all(|b| *b),
                "OR" => t.iter().any(|b| *b),
                _ => t.iter().filter(|b| **b).count() % 2 == 1,
            })
        }
        "NOT" => V::Bool(!truth(&one(0)?)?),
        "IF" => match one(0)? {
            V::Error => V::Error,
            v if truth(&v)? => one(1)?,
            _ => one(2).unwrap_or(V::Bool(false)),
        },
        "IFERROR" | "IFNA" => match one(0)? {
            V::Error => one(1)?,
            v => v,
        },
        "ISBLANK" => V::Bool(one(0)? == V::Empty),
        "ISERROR" | "ISERR" | "ISNA" => V::Bool(one(0)? == V::Error),
        "ISNUMBER" => V::Bool(matches!(one(0)?, V::Num(_))),
        "ISTEXT" => V::Bool(matches!(one(0)?, V::Text(_))),
        "ISNONTEXT" => V::Bool(!matches!(one(0)?, V::Text(_))),
        "ISLOGICAL" => V::Bool(matches!(one(0)?, V::Bool(_))),
        "ISEVEN" | "ISODD" => match number(&one(0)?) {
            Some(v) => V::Bool((v.trunc() % 2.0 == 0.0) == (name == "ISEVEN")),
            None => V::Error,
        },
        "LEN" => V::Num(text(0)?.chars().count() as f64),
        "TRIM" => V::Text(text(0)?.split_whitespace().collect::<Vec<_>>().join(" ")),
        "UPPER" => V::Text(text(0)?.to_uppercase()),
        "LOWER" => V::Text(text(0)?.to_lowercase()),
        "EXACT" => V::Bool(text(0)? == text(1)?),
        "VALUE" => V::Num(num!(0)),
        "LEFT" | "RIGHT" | "MID" => {
            let s: Vec<char> = text(0)?.chars().collect();
            let (from, n) = if name == "MID" {
                (num!(1).max(1.0) as usize - 1, num!(2))
            } else {
                (0, num!(1, 1.0))
            };
            let n = n.max(0.0) as usize;
            let part = if name == "RIGHT" {
                &s[s.len() - n.min(s.len())..]
            } else {
                let from = from.min(s.len());
                &s[from..from.saturating_add(n).min(s.len())]
            };
            V::Text(part.iter().collect())
        }
        "SEARCH" | "FIND" => {
            let (mut a, mut b) = (text(0)?, text(1)?);
            if name == "SEARCH" {
                (a, b) = (a.to_lowercase(), b.to_lowercase());
            }
            b.find(&a)
                .map_or(V::Error, |i| V::Num(b[..i].chars().count() as f64 + 1.0))
        }
        "ROW" | "COLUMN" => {
            let here = if name == "ROW" { at.0 } else { at.1 };
            let there = |a: Area| if name == "ROW" { a.top } else { a.left };
            let i = if args.is_empty() {
                here
            } else {
                there(area(0)?)
            };
            V::Num(f64::from(i) + 1.0)
        }
        "ROWS" => V::Num(area(0).map(|a| f64::from(a.bottom - a.top) + 1.0)?),
        "COLUMNS" => V::Num(area(0).map(|a| f64::from(a.right - a.left) + 1.0)?),
        "MOD" => match (num!(0), num!(1)) {
            (_, 0.0) => V::Error,
            (a, b) => V::Num(a - b * (a / b).floor()),
        },
        "INT" => V::Num(num!(0).floor()),
        "ABS" => V::Num(num!(0).abs()),
        "SIGN" => {
            let v = num!(0);
            V::Num(if v == 0.0 { 0.0 } else { v.signum() })
        }
        "ROUND" => round(num!(0), num!(1, 0.0), f64::round),
        "ROUNDDOWN" | "TRUNC" => round(num!(0), num!(1, 0.0), f64::trunc),
        "ROUNDUP" => round(num!(0), num!(1, 0.0), away),
        "SUM" => V::Num(nums().sum()),
        "MAX" => V::Num(nums().reduce(f64::max).unwrap_or(0.0)),
        "MIN" => V::Num(nums().reduce(f64::min).unwrap_or(0.0)),
        "AVERAGE" => match nums().count() {
            0 => V::Error,
            n => V::Num(nums().sum::<f64>() / n as f64),
        },
        "LARGE" | "SMALL" => {
            let Arg::Range(v, _) = args.first()? else {
                return None;
            };
            let mut n: Vec<f64> = v
                .iter()
                .filter_map(|v| if let V::Num(n) = v { Some(*n) } else { None })
                .collect();
            n.sort_by(f64::total_cmp);
            if name == "LARGE" {
                n.reverse();
            }
            let k = num!(1);
            n.get((k.max(0.0) as usize).wrapping_sub(1))
                .map_or(V::Error, |v| V::Num(*v))
        }
        "COUNT" => V::Num(nums().count() as f64),
        "COUNTA" => V::Num(flat.iter().filter(|v| ***v != V::Empty).count() as f64),
        "COUNTIF" => {
            let Arg::Range(v, _) = args.first()? else {
                return None;
            };
            let want = one(1)?;
            V::Num(v.iter().filter(|v| meets(v, &want)).count() as f64)
        }
        "TODAY" => V::Num(now?.floor()),
        "NOW" => V::Num(now?),
        "YEAR" => V::Num(civil(day!(0), false).0 as f64),
        "MONTH" => V::Num(civil(day!(0), false).1 as f64),
        "DAY" => V::Num(f64::from(civil(day!(0), false).2)),
        "WEEKDAY" => {
            let d = civil(day!(0), false).3;
            V::Num(match num!(1, 1.0) as i64 {
                1 => d + 1,
                2 => (d + 6) % 7 + 1,
                3 => (d + 6) % 7,
                _ => return None,
            } as f64)
        }
        "DATE" => {
            let (y, m, d) = (num!(0).trunc(), num!(1).trunc(), num!(2).trunc());
            if !(0.0..10_000.0).contains(&y) || m.abs() > 1e5 || d.abs() > 1e7 {
                return Some(V::Error);
            }
            let y = if y < 1900.0 { y + 1900.0 } else { y };
            // 1 Ocak 1900'den aylar ve günler sayılır.
            let months = (y - 1900.0) * 12.0 + m - 1.0;
            V::Num(later(1, 'm', months as i64) as f64 + d - 1.0)
        }
        "EDATE" => V::Num(later(day!(0), 'm', num!(1).clamp(-1e5, 1e5) as i64) as f64),
        "EOMONTH" => {
            let d = later(day!(0), 'm', num!(1).clamp(-1e5, 1e5) as i64);
            let first = d - i64::from(civil(d, false).2) + 1;
            V::Num(later(first, 'm', 1) as f64 - 1.0)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::{Cell, Row};

    fn sheet() -> Sheet {
        let row = |i: u32, v: &[f64]| Row {
            index: i,
            cells: v
                .iter()
                .enumerate()
                .map(|(c, n)| Cell {
                    col: c as u32,
                    style: 0,
                    value: Value::Number(*n),
                })
                .collect(),
            ..Default::default()
        };
        Sheet {
            rows: vec![
                row(0, &[1.0, 10.0]),
                row(1, &[2.0, 20.0]),
                row(2, &[3.0, 5.0]),
            ],
            ..Default::default()
        }
    }

    /// A1'e yazılmış formülün A sütununun `row` satırındaki değeri.
    fn eval(f: &str, row: u32) -> Option<V> {
        let s = sheet();
        let names = HashMap::from([
            ("TAVAN".to_owned(), "Bu!$B$2".to_owned()),
            ("KDV".to_owned(), "0.2".to_owned()),
            ("KENDİ".to_owned(), "KENDİ+1".to_owned()),
        ]);
        let cells = |f: &str| match f {
            "'Öbür sayfa'!C4:C4" => vec![(0, "7".to_owned())],
            "'Liste'!A1:A3" => vec![(0, "x".to_owned()), (2, "3".to_owned())],
            _ => vec![],
        };
        let g = Ground {
            name: "Bu",
            names: Some(&names),
            cells: Some(&cells),
            now: Some(46_380.25),
            ..Ground::new(&s)
        };
        g.eval(f, (0, 0), (row, 0))
    }

    #[test]
    fn formulas() {
        let num = |v: f64| Some(V::Num(v));
        let yes = |b: bool| Some(V::Bool(b));
        for (f, row, want) in [
            ("A1*2+B1", 0, num(12.0)),
            ("A1*2+B$1", 2, num(16.0)),
            ("AND($A1>1,B1<=20)", 1, yes(true)),
            ("MOD(ROW(),2)=0", 1, yes(true)),
            ("ISEVEN(ROW())", 1, yes(true)),
            ("ISODD(ROW(A1))", 1, yes(false)),
            ("SUM($A$1:$A$3)=6", 0, yes(true)),
            ("\"a\"\"b\"&\"C\"=\"A\"\"bc\"", 0, yes(true)),
            ("C9=\"\"", 0, yes(true)),
            ("-(1+2)*3%", 0, num(-0.09)),
            ("2^3*2", 0, num(16.0)),
            ("IFERROR(1/0,5)", 0, num(5.0)),
            ("ISERROR(LEFT(1/0,2))", 0, yes(true)),
            ("MID(\"abcdef\",2,3)=\"BCD\"", 0, yes(true)),
            ("LARGE($A$1:$B$3,2)", 0, num(10.0)),
            ("COUNTIF($B$1:$B$3,\">5\")", 0, num(2.0)),
            ("COUNTIF($A$1:$A$3,A1)", 2, num(1.0)),
            // Adlar ve başka sayfalar.
            ("B1>=Tavan", 1, yes(true)),
            ("Bu!$A$3*kdv", 0, num(0.6000000000000001)),
            ("'Öbür sayfa'!$C$4+1", 0, num(8.0)),
            ("COUNTIF(Liste!$A$1:$A$3,\"X\")", 0, num(1.0)),
            // 2026-12-24, perşembe.
            ("TODAY()", 0, num(46_380.0)),
            ("YEAR(TODAY())*100+MONTH(NOW())", 0, num(202_612.0)),
            ("WEEKDAY(TODAY(),2)", 0, num(4.0)),
            ("DATE(2026,12,24)=TODAY()", 0, yes(true)),
            ("DAY(EOMONTH(DATE(2024,1,31),1))", 0, num(29.0)),
            ("EDATE(DATE(2024,1,31),1)-DATE(2024,2,29)", 0, num(0.0)),
        ] {
            assert_eq!(eval(f, row), want, "{f}");
        }
        // Bilinmeyen işlev, yarım formül ve kendini anan ad hesaplanmaz.
        for bad in [
            "VLOOKUP(1,A1:B3,2)",
            "Yok",
            "KENDİ",
            "1+",
            "(1",
            "#REF!",
            "A1:A3",
            "",
        ] {
            assert_eq!(eval(bad, 0), None, "{bad}");
        }
        assert_eq!(eval(&"(".repeat(3000), 0), None);
    }

    #[test]
    fn patterns_do_not_run_away() {
        let c = |s: &str| s.chars().collect::<Vec<_>>();
        assert!(matches(&c("a*c?e"), &c("abbcde")) && !matches(&c("a*c"), &c("abcd")));
        assert!(matches(&c("*"), &[]) && !matches(&c("?"), &[]));
        let long = "a".repeat(20_000);
        assert!(!matches(&c(&format!("{}b", "*a".repeat(200))), &c(&long)));
    }
}
