//! Kategori ekseninin ötesindeki satırlar: üst düzey kategori adları ve grafiğin sayı tablosu.
//! Ölçüler PowerPoint'in yazdığı PDF'lerden alındı.

use super::*;

/// Satırın yüksekliği, yazı boyunun katı.
const PITCH: f64 = 1.4;
/// İlk sütunda adın solu: renk işaretiyle ve işaretsiz; adın sağı.
const KEY: f64 = 12.4;
const PAD: f64 = 2.6;
const MAX_LEVELS: usize = 8;

/// Tablonun bir satırı: serinin adı, işareti ve sayıları.
struct Entry {
    name: String,
    fill: Option<String>,
    line: Option<String>,
    cells: Vec<String>,
}

struct Table {
    style: Type,
    line: String,
    /// Yatay ve dikey iç çizgiler, dış çerçeve, renk işaretleri.
    across: bool,
    down: bool,
    outline: bool,
    keys: bool,
    rows: Vec<Entry>,
}

pub(super) struct Below {
    /// Üst düzeylerin adları, yakından uzağa: ilk kategorisinin sırası ve yazı.
    levels: Vec<Vec<(usize, String)>>,
    table: Option<Table>,
    size: f64,
    line: Option<String>,
}

/// Yatay kategori ekseninin yeri: çizim alanının solu, sağı ve satırların başladığı yer.
pub(super) struct Under {
    pub x0: f64,
    pub x1: f64,
    pub y: f64,
    /// Eksen çizgisi.
    pub axis: f64,
}

impl Below {
    /// `flat`: kategorileri solda olan çubuk grafik; onun sayı tablosu çizilmez.
    pub fn read(cx: &Cx, groups: &[Group], plot: Node, flat: bool, style: &Type) -> Self {
        let many = plot.descendants().find(|n| n.local() == "multiLvlStrCache");
        let levels = many
            .into_iter()
            .flat_map(|m| m.children().filter(|n| n.local() == "lvl"))
            .skip(1)
            .take(MAX_LEVELS)
            .map(|l| {
                let mut names: Vec<(usize, String)> = l
                    .kids("pt")
                    .take(MAX_POINTS)
                    .filter_map(|p| {
                        Some((p.attr("idx")?.parse().ok()?, p.kid("v")?.text()?.into()))
                    })
                    .collect();
                names.sort_by_key(|n| n.0);
                names
            })
            .filter(|l: &Vec<_>| !l.is_empty())
            .collect();
        let table = plot.kid("dTable").filter(|_| !flat).map(|d| {
            let own = d.kid("spPr").and_then(|p| p.kid("ln"));
            let edge = line(own, cx.kit.palette, Some((0.75, GREY.into())));
            Table {
                style: cx.styled(&cx.base, Some(d)),
                line: edge.map_or("none".into(), |l| l.code),
                across: on(d, "showHorzBorder"),
                down: on(d, "showVertBorder"),
                outline: on(d, "showOutline"),
                keys: on(d, "showKeys"),
                rows: entries(cx, groups),
            }
        });
        Below {
            levels,
            table,
            size: style.size,
            line: None,
        }
    }

    /// Üst düzeyleri ayıran çizginin kodu; kategori ekseninin çizgisidir.
    pub fn lined(mut self, l: Option<&Stroke>) -> Self {
        self.line = l.map(|l| l.code.clone());
        self
    }

    pub fn table(&self) -> bool {
        self.table.is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.table.is_none() && self.levels.is_empty()
    }

    fn pitch(&self) -> f64 {
        self.table.as_ref().map_or(self.size, |t| t.style.size) * PITCH
    }

    /// Kategori adlarından sonra gelen satırların yüksekliği; tabloda adların satırı da içindedir.
    pub fn tall(&self) -> f64 {
        let rows = self.table.as_ref().map_or(0, |t| t.rows.len() + 1);
        (self.levels.len() + rows) as f64 * self.pitch()
    }

    /// Tablonun ilk sütununun eni.
    pub fn side(&self, cx: &Cx) -> f64 {
        self.table.as_ref().map_or(0.0, |t| {
            let names = t.rows.iter().map(|r| cx.width(&t.style, &r.name));
            names.fold(0.0, f64::max).min(cx.w * 0.4) + t.lead() + PAD
        })
    }

    /// Düzeyin adları ve kapsadıkları: kaçıncı kategoriden kaçıncıya.
    fn spans(level: &[(usize, String)], count: usize) -> Vec<(usize, usize, &str)> {
        let ends = level.iter().skip(1).map(|n| n.0).chain([count]);
        let all = level.iter().zip(ends);
        all.map(|((from, name), to)| (*from, to.min(count), name.as_str()))
            .filter(|s| s.0 < s.1)
            .collect()
    }

    /// Yatay eksenin altı. `names`: tablonun ilk satırına yazılacak kategori adları; `at`: 0–1 arasındaki
    /// yer → x; `reversed` eksende sol ve sağ yer değiştirir.
    pub fn draw(
        &self,
        cx: &mut Cx,
        names: &[(usize, String)],
        count: usize,
        s: &Under,
        at: &dyn Fn(f64) -> f64,
    ) {
        let count = count.max(1);
        let pitch = self.pitch();
        let edge = |i: usize| at(i as f64 / count as f64);
        let style = match &self.table {
            Some(t) => t.style.clone(),
            None => Type { ..cx.base.clone() },
        };
        let mut y = s.y;
        let rule = match &self.table {
            Some(t) => t.down.then(|| t.line.clone()),
            None => self.line.clone(),
        };
        if self.table.is_some() {
            let fitted = fit(
                cx,
                &style,
                names.iter().map(|n| n.1.as_str()),
                (edge(1) - edge(0)).abs(),
            );
            for (i, n) in names {
                put(
                    cx,
                    (edge(*i) + edge(i + 1)) / 2.0,
                    y + pitch / 2.0,
                    At::Center,
                    n,
                    &fitted,
                );
            }
            if let Some(l) = &rule {
                (0..=count).for_each(|i| cx.segment((edge(i), y), (edge(i), y + pitch), l));
            }
            y += pitch;
        }
        for level in &self.levels {
            for (from, to, name) in Self::spans(level, count) {
                let (a, b) = (edge(from), edge(to));
                let fitted = fit(cx, &style, [name], (b - a).abs());
                put(
                    cx,
                    (a + b) / 2.0,
                    y + pitch / 2.0,
                    At::Center,
                    name,
                    &fitted,
                );
                if let Some(l) = &rule {
                    let top = if self.table.is_some() { y } else { s.axis };
                    cx.segment((a, top), (a, y + pitch), l);
                    cx.segment((b, top), (b, y + pitch), l);
                }
            }
            y += pitch;
        }
        let Some(t) = &self.table else { return };
        let left = s.x0 - self.side(cx);
        let cells = t
            .rows
            .iter()
            .flat_map(|r| r.cells.iter().map(String::as_str));
        let fitted = fit(cx, &style, cells, (edge(1) - edge(0)).abs());
        for (r, row) in t.rows.iter().enumerate() {
            let mid = y + (r as f64 + 0.5) * pitch;
            if t.keys {
                if let Some(f) = &row.fill {
                    cx.rect(left + 3.6, mid - 3.0, 6.0, 6.0, f, "none");
                } else if let Some(l) = &row.line {
                    cx.segment((left + 2.0, mid), (left + 11.0, mid), l);
                }
            }
            let room = s.x0 - left - t.lead() - PAD;
            let own = fit(cx, &t.style, [row.name.as_str()], room + PAD);
            put(cx, left + t.lead(), mid, At::Left, &row.name, &own);
            for (i, c) in row.cells.iter().enumerate().take(count) {
                put(
                    cx,
                    (edge(i) + edge(i + 1)) / 2.0,
                    mid,
                    At::Center,
                    c,
                    &fitted,
                );
            }
        }
        let end = y + t.rows.len() as f64 * pitch;
        if t.down {
            for i in 0..=count {
                cx.segment((edge(i), y), (edge(i), end), &t.line);
            }
        }
        for r in 0..=t.rows.len() {
            let side = r == 0 || r == t.rows.len();
            if t.across || side && t.outline {
                let at = y + r as f64 * pitch;
                cx.segment((left, at), (s.x1, at), &t.line);
            }
        }
        if t.outline {
            cx.segment((left, y), (left, end), &t.line);
            cx.segment((s.x1, s.y), (s.x1, end), &t.line);
        }
    }

    /// Kategorileri solda olan grafik: üst düzeyler adların solunda, dik yazılır. `x`: adların solu.
    pub fn draw_side(&self, cx: &mut Cx, count: usize, x: f64, axis: f64, at: &dyn Fn(f64) -> f64) {
        let count = count.max(1);
        let pitch = self.pitch();
        let style = cx.base.clone();
        for (k, level) in self.levels.iter().enumerate() {
            let mid = x - (k as f64 + 0.5) * pitch;
            for (from, to, name) in Self::spans(level, count) {
                let (a, b) = (at(from as f64 / count as f64), at(to as f64 / count as f64));
                let fitted = fit(cx, &style, [name], (b - a).abs());
                let (row, half) = cx.line(&fitted);
                cx.text(
                    mid + half - row / 2.0,
                    (a + b) / 2.0,
                    At::Center,
                    -90.0,
                    name,
                    &fitted,
                );
                if let Some(l) = &self.line {
                    cx.segment((axis, a), (mid - pitch / 2.0, a), l);
                    cx.segment((axis, b), (mid - pitch / 2.0, b), l);
                }
            }
        }
    }
}

impl Table {
    fn lead(&self) -> f64 {
        if self.keys {
            KEY
        } else {
            PAD
        }
    }
}

/// Ortası `y`de duran yazı.
fn put(cx: &mut Cx, x: f64, y: f64, at: At, s: &str, t: &Type) {
    let (row, mid) = cx.line(t);
    cx.text(x, y + mid - row / 2.0, at, 0.0, s, t);
}

/// Yazılar yerine sığmıyorsa boyu küçültülmüş biçim.
fn fit<'s>(cx: &Cx, t: &Type, all: impl IntoIterator<Item = &'s str>, room: f64) -> Type {
    let widest = all.into_iter().map(|s| cx.width(t, s)).fold(0.0, f64::max);
    let mut t = t.clone();
    if widest > room - 1.0 {
        t.size *= ((room - 1.0) / widest).clamp(0.3, 1.0);
    }
    t
}

/// Serilerin tablodaki sırası: üst üste duranlar göründükleri gibi, üstteki önce.
fn entries(cx: &Cx, groups: &[Group]) -> Vec<Entry> {
    let mut out: Vec<Entry> = vec![];
    for g in groups {
        let from = out.len();
        out.extend(g.series.iter().map(|s| {
            let lined = g.kind.lined();
            Entry {
                name: s.name.clone(),
                fill: (!lined).then(|| s.fill.clone()),
                line: s.line.as_ref().filter(|_| lined).map(|l| l.code.clone()),
                cells: s
                    .vals
                    .iter()
                    .map(|v| v.map_or(String::new(), |v| cx.show(v, &s.code)))
                    .collect(),
            }
        }));
        if g.stacked {
            out[from..].reverse();
        }
    }
    out
}
