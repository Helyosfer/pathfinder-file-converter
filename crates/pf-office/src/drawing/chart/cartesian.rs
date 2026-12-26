//! Eksenli grafikler: sütun, çubuk, çizgi, alan, dağılım, balon ve borsa.

use super::below::{Below, Under};
use super::scale::{Scale, Span};
use super::*;
use crate::xlsx::numfmt::{builtin, civil, later};

/// Eksen çizgisiyle yazısı arasındaki boşluk: yandaki ve alttaki (üstteki) eksende.
const GAP_X: f64 = 10.0;
const GAP_Y: f64 = 8.3;
const TICK: f64 = 3.5;
/// Eksen başlığının kendi satırından başka kapladığı yer (yanda).
const TITLE_X: f64 = 12.0;

/// Kategori ekseni. Noktalar eşit aralıklı yuvalarda durur; tarih ekseninde yuva bir birimdir
/// (gün, ay, yıl), noktası olmayan yuvalar boş kalır.
struct Slots {
    count: usize,
    at: Vec<Option<usize>>,
    names: Vec<(usize, String)>,
    between: bool,
}

impl Slots {
    fn place(&self, i: usize) -> f64 {
        let n = self.count as f64;
        match (self.between, self.count) {
            (true, _) => (i as f64 + 0.5) / n,
            (false, 0 | 1) => 0.5,
            _ => i as f64 / (n - 1.0),
        }
    }

    /// Bir yuvanın payı.
    fn share(&self) -> f64 {
        let n = self.count as f64;
        1.0 / if self.between { n } else { (n - 1.0).max(1.0) }
    }
}

/// Tarih ekseni: her noktanın günü.
struct Dates {
    unit: char,
    days: Vec<Option<i64>>,
    first: i64,
    last: i64,
}

fn civil_index(day: i64, unit: char) -> i64 {
    let (y, m, ..) = civil(day, false);
    match unit {
        'y' => y,
        'm' => y * 12 + m as i64 - 1,
        _ => day,
    }
}

impl Dates {
    fn read(axis: &Axis, groups: &[Group]) -> Option<Dates> {
        if !axis.date {
            return None;
        }
        let s = groups
            .iter()
            .flat_map(|g| &g.series)
            .find(|s| s.xs.iter().flatten().next().is_some())?;
        let days: Vec<Option<i64>> =
            s.xs.iter()
                .map(|v| {
                    v.filter(|v| (1.0..2_958_000.0).contains(v))
                        .map(|v| v as i64)
                })
                .collect();
        let mut sorted: Vec<i64> = days.iter().copied().flatten().collect();
        sorted.sort_unstable();
        sorted.dedup();
        let edge = |v: Option<f64>| v.filter(|v| (1.0..2_958_000.0).contains(v));
        let first = edge(axis.min).map_or(*sorted.first()?, |v| v as i64);
        let last = edge(axis.max).map_or(*sorted.last()?, |v| v as i64);
        let last = last.max(first);
        let near = sorted.windows(2).map(|w| w[1] - w[0]).min().unwrap_or(1);
        let unit = axis.base.unwrap_or(match near {
            0..=27 => 'd',
            28..=364 => 'm',
            _ => 'y',
        });
        Some(Dates {
            unit,
            days,
            first,
            last,
        })
    }

    fn slots(&self, between: bool) -> Slots {
        let from = civil_index(self.first, self.unit);
        let at = |d: i64| usize::try_from(civil_index(d, self.unit) - from).ok();
        Slots {
            count: at(self.last).unwrap_or(0).min(100_000) + 1,
            at: self
                .days
                .iter()
                .map(|d| d.filter(|d| *d <= self.last).and_then(at))
                .collect(),
            names: vec![],
            between,
        }
    }

    /// Yazılacak tarihler: aralık, yazıları (45° dönük de olsa) sığan ilk adımdır.
    fn names(
        &self,
        cx: &Cx,
        axis: &Axis,
        code: &str,
        slots: &Slots,
        fit: f64,
    ) -> Vec<(usize, String)> {
        const STEPS: [(char, i64); 16] = [
            ('d', 1),
            ('d', 2),
            ('d', 7),
            ('d', 14),
            ('m', 1),
            ('m', 2),
            ('m', 3),
            ('m', 4),
            ('m', 6),
            ('y', 1),
            ('y', 2),
            ('y', 5),
            ('y', 10),
            ('y', 20),
            ('y', 50),
            ('y', 100),
        ];
        let days = |u: char| match u {
            'd' => 1.0,
            'm' => 30.0,
            _ => 365.0,
        };
        let span = (self.last - self.first) as f64 + days(self.unit);
        let auto = STEPS
            .into_iter()
            .filter(|(u, _)| days(*u) >= days(self.unit))
            .find(|(u, k)| span / (days(*u) * *k as f64) <= fit)
            .unwrap_or(STEPS[15]);
        let own = axis
            .unit
            .filter(|k| (1.0..100_000.0).contains(k))
            .map(|k| (axis.step.unwrap_or(self.unit), k as i64));
        let (unit, k) = own.unwrap_or(auto);
        let from = civil_index(self.first, self.unit);
        // Birimi ay ya da yıl olan eksende yazı, birimin ilk günüdür.
        let (_, month, day, _) = civil(self.first, false);
        let start = match self.unit {
            'm' => self.first - i64::from(day) + 1,
            'y' => later(self.first - i64::from(day) + 1, 'm', 1 - month as i64),
            _ => self.first,
        };
        (0..2000)
            .map(|j| later(start, unit, j * k))
            .take_while(|d| *d <= self.last)
            .filter_map(|d| {
                let i = usize::try_from(civil_index(d, self.unit) - from).ok()?;
                (i < slots.count).then(|| (i, cx.show(d as f64, code)))
            })
            .collect()
    }
}

/// Kategori yazılarının dizilişi.
#[derive(Clone, Copy, Debug)]
struct Fit {
    turn: f64,
    every: usize,
    /// Yazıların eksene dik boyu.
    tall: f64,
}

/// Yazılar sığıyorsa düz; olmazsa satırlara bölünür, sonra 45°, sonra 90° döner. Hiçbiri
/// sığmıyorsa arada bir yazılır. `step`: iki yazı arası, `limit`: ayrılabilecek en çok yer.
fn arrange(
    cx: &Cx,
    names: &mut [(usize, String)],
    t: &Type,
    own: Option<f64>,
    skip: Option<usize>,
    step: f64,
    limit: f64,
) -> Fit {
    let (row, _) = cx.line(t);
    let wide = |s: &str| s.split('\n').map(|l| cx.width(t, l)).fold(0.0, f64::max);
    let step = step * skip.unwrap_or(1) as f64;
    let widest = names.iter().map(|n| wide(&n.1)).fold(0.0, f64::max);
    let air = t.size * 0.3;
    let lines = |names: &[(usize, String)]| {
        let n = names.iter().map(|n| n.1.split('\n').count()).max();
        n.unwrap_or(1) as f64
    };
    let every = skip.unwrap_or(1);
    let flat = |names: &[(usize, String)], every: usize| Fit {
        turn: 0.0,
        every,
        tall: lines(names) * row,
    };
    let slanted = own.filter(|a| a.abs() > 1.0);
    if slanted.is_none() {
        if widest + air <= step {
            return flat(names, every);
        }
        let folded: Vec<String> = names.iter().map(|n| cx.fold(&n.1, t, step - air)).collect();
        let room = folded
            .iter()
            .all(|f| wide(f) + air <= step && f.split('\n').count() <= 5);
        if room || own.is_some() {
            for (n, f) in names.iter_mut().zip(folded) {
                n.1 = f;
            }
            return flat(names, every);
        }
        if step < row * 1.4 && widest + air <= row * 1.4 {
            let more = ((widest + air) / step.max(0.01)).ceil().clamp(1.0, 1e5);
            return flat(names, every * more as usize);
        }
    }
    let turn = slanted.unwrap_or(if step >= row * 1.4 { -45.0 } else { -90.0 });
    let (sin, cos) = turn.to_radians().sin_cos();
    let (sin, cos) = (sin.abs().max(0.05), cos.abs());
    // Çok uzun yazı kesilir.
    let most = ((limit - row * cos) / sin).max(t.size * 2.0);
    if widest > most {
        for n in names.iter_mut().filter(|n| wide(&n.1) > most) {
            let mut short = String::new();
            for c in n.1.replace('\n', " ").chars() {
                short.push(c);
                if cx.width(t, &short) + t.size * 0.8 > most {
                    break;
                }
            }
            n.1 = short.trim_end().to_owned() + "...";
        }
    }
    let more = (row / (step * sin).max(0.01)).ceil().clamp(1.0, 1e5) as usize;
    Fit {
        turn,
        every: every
            * if slanted.is_some() || turn == -90.0 {
                more
            } else {
                1
            },
        tall: widest.min(most) * sin + row * cos,
    }
}

/// Eksenin karşı eksendeki yeri (0–1): çizgisi, yazıları ve yazıların uzak yanda oluşu.
#[derive(Clone, Copy, Debug)]
struct Seat {
    line: f64,
    text: f64,
    far: bool,
}

/// `zero`: karşı eksenin kendiliğinden kesildiği yer; `at`: karşı eksendeki değerin yeri.
fn seat(a: Option<&Axis>, zero: f64, reversed: bool, at: impl Fn(f64) -> f64) -> Seat {
    let (low, high) = if reversed { (1.0, 0.0) } else { (0.0, 1.0) };
    let line = match a.map_or(Cross::Auto, |a| a.cross) {
        Cross::Auto => zero,
        Cross::Min => low,
        Cross::Max => high,
        Cross::At(v) => at(v),
    }
    .clamp(0.0, 1.0);
    let text = match a.map_or(Beside::Next, |a| a.beside) {
        Beside::Low => low,
        Beside::High => high,
        _ => line,
    };
    Seat {
        line,
        text,
        far: text > 0.999,
    }
}

fn value_axis<'a>(g: &Group, axes: &'a [Axis]) -> Option<&'a Axis> {
    let mut mine = axes.iter().filter(|a| a.value && g.axes.contains(&a.id));
    if g.kind.free() {
        // Dağılımda iki değer ekseni vardır; dikey olan y'dir.
        let mine: Vec<&Axis> = mine.collect();
        mine.iter()
            .rev()
            .find(|a| matches!(a.side, 'l' | 'r'))
            .or(mine.last())
            .copied()
    } else {
        mine.next()
    }
}

/// Bir değer ekseni ve verisinin uçları.
struct Values<'a> {
    axis: Option<&'a Axis>,
    lo: f64,
    hi: f64,
    percent: bool,
    code: String,
}

/// `drawn`: nokta çizilecek mi (tarih ekseninde tarihi olmayan çizilmez).
fn values<'a>(
    groups: &[Group],
    axes: &'a [Axis],
    locale: Locale,
    n: usize,
    drawn: &dyn Fn(usize) -> bool,
) -> Vec<Values<'a>> {
    let mut out: Vec<Values> = vec![];
    for g in groups {
        let axis = value_axis(g, axes);
        let known = out
            .iter()
            .position(|v| v.axis.map(|a| &a.id) == axis.map(|a| &a.id));
        let k = known.unwrap_or_else(|| {
            let own = g.series.first().map_or("General", |s| &s.code);
            let code = axis.and_then(|a| a.code.as_deref()).unwrap_or(own);
            let code = if g.percent && !code.contains('%') {
                builtin(9, locale).into_owned()
            } else {
                code.to_owned()
            };
            out.push(Values {
                axis,
                lo: f64::MAX,
                hi: f64::MIN,
                percent: false,
                code,
            });
            out.len() - 1
        });
        let v = &mut out[k];
        v.percent |= g.percent;
        if g.percent {
            let minus = g
                .series
                .iter()
                .any(|s| s.vals.iter().flatten().any(|v| *v < 0.0));
            (v.lo, v.hi) = (if minus { -1.0 } else { v.lo.min(0.0) }, 1.0);
        } else if g.stacked {
            for i in (0..n).filter(|i| drawn(*i)) {
                let (mut up, mut down) = (0.0, 0.0);
                for x in g.series.iter().filter_map(|s| *s.vals.get(i)?) {
                    if x >= 0.0 {
                        up += x
                    } else {
                        down += x
                    }
                }
                (v.lo, v.hi) = (v.lo.min(down), v.hi.max(up));
            }
        } else {
            for s in &g.series {
                for (_, x) in s.vals.iter().enumerate().filter(|(i, _)| drawn(*i)) {
                    let Some(x) = *x else { continue };
                    (v.lo, v.hi) = (v.lo.min(x), v.hi.max(x));
                }
            }
        }
    }
    out
}

/// Çizim alanının son hali: ölçekler, yazılar ve yanlardaki yer.
struct Shape {
    scales: Vec<Scale>,
    texts: Vec<Vec<(f64, String)>>,
    x: Option<Scale>,
    x_texts: Vec<(f64, String)>,
    names: Vec<(usize, String)>,
    fit: Fit,
    margin: [f64; 4],
    /// Yandaki eksen yazılarının (eksene dik) boyu.
    text: [f64; 4],
}

pub(super) fn draw(cx: &mut Cx, groups: &[Group], axes: &[Axis], plot: Node, field: &Field) {
    let flat = groups.iter().any(|g| g.kind == Kind::Bar);
    let free = groups[0].kind.free();
    let points = groups
        .iter()
        .flat_map(|g| &g.series)
        .map(|s| s.vals.len().max(s.cats.len()))
        .max()
        .unwrap_or(0)
        .max(1);
    let upright = value_axis(&groups[0], axes).map(|a| &a.id);
    let cat = axes.iter().find(|a| {
        groups[0].axes.contains(&a.id) && a.value == free && (!free || upright != Some(&a.id))
    });
    let cat_style = cat.map_or(cx.base.clone(), |a| a.style.clone());
    let below = Below::read(cx, groups, plot, flat || free, &cat_style);
    let below = below.lined(cat.filter(|a| !a.deleted).and_then(|a| a.line.as_ref()));
    let dates = cat
        .and_then(|a| Dates::read(a, groups))
        .filter(|_| !free && !below.table());
    let all = values(groups, axes, cx.kit.locale, points, &|i| {
        dates
            .as_ref()
            .is_none_or(|d| d.days.get(i).copied().flatten().is_some())
    });
    let bars = groups
        .iter()
        .any(|g| matches!(g.kind, Kind::Bar | Kind::Column));
    let between = bars
        || all[0]
            .axis
            .and_then(|a| a.between)
            .unwrap_or(groups.iter().any(|g| g.kind != Kind::Area));
    let mut slots = match &dates {
        Some(d) => d.slots(between),
        None => Slots {
            count: points,
            at: (0..points).map(Some).collect(),
            names: vec![],
            between,
        },
    };
    if dates.is_none() && !free {
        let s = groups
            .iter()
            .flat_map(|g| &g.series)
            .find(|s| !s.cats.is_empty());
        let cats = s.map_or(&[][..], |s| &s.cats);
        slots.names = (0..points)
            .map(|i| {
                let own = cats.get(i).filter(|c| !c.is_empty()).cloned();
                (i, own.unwrap_or((i + 1).to_string()))
            })
            .collect();
    }
    let cat_code = cat
        .and_then(|a| a.code.clone())
        .or_else(|| groups[0].series[0].cat_code.clone())
        .unwrap_or("General".into());
    let styles: Vec<Type> = all
        .iter()
        .map(|v| v.axis.map_or(cx.base.clone(), |a| a.style.clone()))
        .collect();
    let style = |k: usize| styles[k].clone();
    let shown = |a: Option<&Axis>| a.is_none_or(Axis::shown);
    let cat_rev = cat.is_some_and(|a| a.reversed);
    let xs = groups
        .iter()
        .flat_map(|g| &g.series)
        .flat_map(|s| s.xs.iter().flatten());
    let (x_lo, x_hi) = xs.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    let (x_lo, x_hi) = if x_lo > x_hi {
        (1.0, points as f64)
    } else {
        (x_lo, x_hi)
    };

    // Yer, ölçeklere; ölçekler de yere bağlıdır: birkaç kez ölçülür.
    let [l, t, r, b] = field.rect;
    let mut size = if field.exact {
        (r - l, b - t)
    } else {
        ((r - l) * 0.85, (b - t) * 0.8)
    };
    let measure = |cx: &Cx, (pw, ph): (f64, f64)| -> Shape {
        // Yatay eksende yazıların eni de araya sığmalıdır.
        let across = |s: Span, a: Option<&Axis>, t: &Type, code: &str| {
            let texts = |sc: &Scale| -> Vec<(f64, String)> {
                let v = sc.ticks().into_iter();
                v.map(|v| (v, cx.show(v, code))).collect()
            };
            let sc = Scale::new(s, a);
            let list = texts(&sc);
            let widest = list.iter().map(|x| cx.width(t, &x.1)).fold(0.0, f64::max);
            let need = widest + t.size * 0.5;
            if need <= s.room {
                return (sc, list);
            }
            let sc = Scale::new(Span { room: need, ..s }, a);
            let list = texts(&sc);
            (sc, list)
        };
        let mut scales = vec![];
        let mut texts = vec![];
        for (k, v) in all.iter().enumerate() {
            let t = style(k);
            let s = Span {
                lo: v.lo,
                hi: v.hi,
                exact: v.percent,
                length: if flat { pw } else { ph },
                room: if flat {
                    t.size * 3.33
                } else {
                    cx.line(&t).0 * 1.06
                },
            };
            if flat {
                let (sc, list) = across(s, v.axis, &t, &v.code);
                scales.push(sc);
                texts.push(list);
            } else {
                let sc = Scale::new(s, v.axis);
                texts.push(
                    sc.ticks()
                        .into_iter()
                        .map(|x| (x, cx.show(x, &v.code)))
                        .collect(),
                );
                scales.push(sc);
            }
        }
        let mut names = slots.names.clone();
        let mut fit = Fit {
            turn: 0.0,
            every: 1,
            tall: cx.line(&cat_style).0,
        };
        let (mut x, mut x_texts) = (None, vec![]);
        let row = cx.line(&cat_style).0;
        if free {
            let s = Span {
                lo: x_lo,
                hi: x_hi,
                exact: false,
                length: pw,
                room: cat_style.size * 3.33,
            };
            let (sc, list) = across(s, cat, &cat_style, &cat_code);
            (x, x_texts) = (Some(sc), list);
        } else if flat {
            let most = (r - l) * 0.4;
            for n in &mut names {
                n.1 = cx.fold(&n.1, &cat_style, most);
            }
            let rows = names.iter().map(|n| n.1.split('\n').count()).max();
            let need = rows.unwrap_or(1) as f64 * row;
            let step = ph * slots.share();
            let wide = names
                .iter()
                .flat_map(|n| n.1.split('\n'))
                .map(|l| cx.width(&cat_style, l))
                .fold(0.0, f64::max);
            fit = Fit {
                turn: 0.0,
                every: cat
                    .and_then(|a| a.skip)
                    .unwrap_or((need / step.max(0.01)).ceil().clamp(1.0, 1e5) as usize),
                tall: wide.min(most),
            };
        } else {
            let (own, skip) = cat.map_or((None, None), |a| (a.turn, a.skip));
            let mut step = pw * slots.share();
            let mut skip = skip;
            if let (Some(d), Some(a)) = (&dates, cat) {
                names = d.names(cx, a, &cat_code, &slots, pw / (row * 1.2));
                step = pw / names.len().max(1) as f64;
                skip = None;
            }
            fit = arrange(cx, &mut names, &cat_style, own, skip, step, (b - t) * 0.4);
        }
        if below.table() {
            (fit.turn, fit.every) = (0.0, 1);
            names = slots.names.clone();
            fit.tall = below.tall() - GAP_Y;
        } else if !free && !dates.is_some() {
            fit.tall += below.tall();
        }

        // Yanlardaki yer.
        let mut text = [0.0f64; 4];
        let mut title = [0.0f64; 4];
        let mut put = |k: usize, tall: f64, a: Option<&Axis>, there: bool, shows: bool| {
            if shows && there {
                text[k] = text[k].max(tall);
            }
            if let Some(h) = a
                .filter(|a| !a.deleted)
                .and_then(|a| a.title.as_ref())
                .filter(|h| !h.overlay)
            {
                let row = cx.line(&h.style).0;
                let lines = h.text.split('\n').count() as f64;
                title[k] = if k % 2 == 1 {
                    lines * row + TITLE
                } else if h.turn == Some(0.0) {
                    cx.width(&h.style, &h.text) + TITLE_X
                } else {
                    lines * row + TITLE_X
                };
            }
        };
        let first = &scales[0];
        let c = seat(cat, first.zero(), first.reversed, |v| first.at(v));
        let k = match (flat, c.far) {
            (true, false) => 0,
            (true, true) => 2,
            (false, false) => 3,
            (false, true) => 1,
        };
        put(k, fit.tall, cat, c.text < 0.001 || c.far, shown(cat));
        for (i, v) in all.iter().enumerate() {
            let s = value_seat(v.axis, i, x.as_ref(), cat_rev, &slots);
            let t = style(i);
            let wide = texts[i].iter().map(|x| cx.width(&t, &x.1));
            let wide = wide.fold(0.0, f64::max);
            let (k, tall) = match (flat, s.far) {
                (false, false) => (0, wide),
                (false, true) => (2, wide),
                (true, false) => (3, cx.line(&t).0),
                (true, true) => (1, cx.line(&t).0),
            };
            put(k, tall, v.axis, s.text < 0.001 || s.far, shown(v.axis));
        }
        text[0] = text[0].max(below.side(cx) - GAP_X);
        let mut margin = [0.0; 4];
        for k in 0..4 {
            let gap = if k % 2 == 1 { GAP_Y } else { GAP_X };
            margin[k] = title[k]
                + if text[k] > 0.0 {
                    field.foot[k] + gap + text[k]
                } else {
                    field.free[k]
                };
        }
        // Yatay değer ekseninin son yazısı çizim alanından yarım boy taşar.
        let ends = if flat { &texts[0] } else { &x_texts };
        let half = |x: Option<&(f64, String)>| {
            let t = if flat { style(0) } else { cat_style.clone() };
            x.map_or(0.0, |x| cx.width(&t, &x.1) / 2.0)
        };
        if (flat && shown(all[0].axis)) || (free && shown(cat)) {
            margin[2] = margin[2].max(field.foot[2] + half(ends.last()));
            margin[0] = margin[0].max(field.foot[0] + half(ends.first()));
        }
        if field.exact {
            margin = [0.0; 4];
        }
        Shape {
            scales,
            texts,
            x,
            x_texts,
            names,
            fit,
            margin,
            text,
        }
    };
    let mut shape = measure(cx, size);
    for _ in 0..2 {
        let m = shape.margin;
        size = (
            (r - l - m[0] - m[2]).max(5.0),
            (b - t - m[1] - m[3]).max(5.0),
        );
        shape = measure(cx, size);
    }
    let m = shape.margin;
    let (x0, y0) = (l + m[0], t + m[1]);
    let (x1, y1) = ((r - m[2]).max(x0 + 5.0), (b - m[3]).max(y0 + 5.0));
    let (pw, ph) = (x1 - x0, y1 - y0);
    if let Some(s) = plot.kid("spPr") {
        let f = fill(s, cx.kit.palette, None);
        let l = line(s.kid("ln"), cx.kit.palette, None);
        cx.rect(
            x0,
            y0,
            pw,
            ph,
            f.paint().unwrap_or("none"),
            l.as_ref().map_or("none", |l| &l.code),
        );
    }
    // Kategori (0–1) ve değer (0–1) → nokta.
    let turned = cat_rev && !free;
    let to = |c: f64, v: f64| {
        let c = if turned { 1.0 - c } else { c };
        if flat {
            (x0 + v * pw, y1 - c * ph)
        } else {
            (x0 + c * pw, y1 - v * ph)
        }
    };

    // Kılavuz çizgileri.
    if let Some(a) = cat {
        let edges = |n: usize| -> Vec<f64> {
            let last = if slots.between { n } else { n.max(2) - 1 };
            let step = last.div_ceil(500).max(1);
            (0..=last)
                .step_by(step)
                .map(|i| i as f64 / last as f64)
                .collect()
        };
        for (g, minor) in [(&a.minor_grid, true), (&a.grid, false)] {
            let Some(g) = g else { continue };
            let at = match &shape.x {
                Some(x) if minor => x.minor(a.minor_unit).iter().map(|v| x.at(*v)).collect(),
                Some(x) => x.ticks().iter().map(|v| x.at(*v)).collect(),
                None => edges(slots.count),
            };
            for c in at {
                cx.segment(to(c, 0.0), to(c, 1.0), &g.code);
            }
        }
    }
    for (v, sc) in all.iter().zip(&shape.scales) {
        let Some(a) = v.axis else { continue };
        for (g, minor) in [(&a.minor_grid, true), (&a.grid, false)] {
            let Some(g) = g else { continue };
            let at = if minor {
                sc.minor(a.minor_unit)
            } else {
                sc.ticks()
            };
            for v in at {
                cx.segment(to(0.0, sc.at(v)), to(1.0, sc.at(v)), &g.code);
            }
        }
    }

    // Seriler; çizgiler sütunların üstünde kalır.
    let blanks = plot.parent().and_then(|c| c.val("dispBlanksAs"));
    let mut late = vec![];
    let mut sorted: Vec<&Group> = groups.iter().collect();
    sorted.sort_by_key(|g| match g.kind {
        Kind::Area => 0,
        Kind::Column | Kind::Bar => 1,
        _ => 2,
    });
    for g in sorted {
        let own = value_axis(g, axes).map(|a| &a.id);
        let k = all.iter().position(|v| v.axis.map(|a| &a.id) == own);
        let stage = Stage {
            scale: shape.scales[k.unwrap_or(0)],
            x: shape.x,
            slots: &slots,
            cats: groups
                .iter()
                .flat_map(|g| &g.series)
                .map(|s| &s.cats)
                .find(|c| !c.is_empty()),
            to: &to,
            flat,
            size: (pw, ph),
            blanks,
        };
        stage.group(cx, g, points, &mut late);
    }

    // Eksenler ve yazıları.
    let line_of = |a: Option<&Axis>| match a {
        Some(a) if a.deleted => None,
        Some(a) => a.line.clone(),
        None => Some(super::super::color::stroke(0.75, GREY, None)),
    };
    let sc = shape.scales[0];
    let c = seat(cat, sc.zero(), sc.reversed, |v| sc.at(v));
    if let Some(l) = line_of(cat) {
        cx.segment(to(0.0, c.line), to(1.0, c.line), &l.code);
        let major = cat.map_or(Tick::Out, |a| a.major);
        let at: Vec<f64> = match &shape.x {
            Some(x) => x.ticks().iter().map(|v| x.at(*v)).collect(),
            None => {
                let last = if slots.between {
                    slots.count
                } else {
                    slots.count.max(2) - 1
                };
                let step = shape.fit.every.max(last.div_ceil(200)).max(1);
                (0..=last)
                    .step_by(step)
                    .map(|i| i as f64 / last as f64)
                    .collect()
            }
        };
        for v in at {
            ticks(cx, to(v, c.line), major, !flat, c.far, 1.0, &l.code);
        }
    }
    let (row, mid) = cx.line(&cat_style);
    let slot = |v: f64| to(v, 0.0).0;
    if below.table() {
        let s = Under {
            x0,
            x1,
            y: y1,
            axis: y1,
        };
        below.draw(cx, &shape.names, slots.count, &s, &slot);
    } else if !below.is_empty() && shown(cat) && !free && dates.is_none() {
        // Üst düzeyler, en alttaki düzeyin yazılarından sonra gelir.
        let own = shape.fit.tall - below.tall();
        let (x, y) = to(0.0, c.text);
        if flat && !c.far {
            let at = |v: f64| to(v, 0.0).1;
            below.draw_side(cx, slots.count, x - GAP_X - own, x, &at);
        } else if !flat && !c.far {
            let below_names = y + GAP_Y + own;
            // Eğik adların arasından geçen çizgi onları keserdi; altlarından başlar.
            let s = Under {
                x0,
                x1,
                y: below_names,
                axis: if shape.fit.turn == 0.0 {
                    y
                } else {
                    below_names
                },
            };
            below.draw(cx, &[], slots.count, &s, &slot);
        }
    }
    if shown(cat) && !below.table() {
        let t = cat_style.clone();
        let y = |p: (f64, f64), tall: f64| {
            // Yazı bloğunun ortası.
            if c.far {
                p.1 - GAP_Y - tall / 2.0 + (mid - row / 2.0)
            } else {
                p.1 + GAP_Y + tall / 2.0 + (mid - row / 2.0)
            }
        };
        if let Some(x) = &shape.x {
            for (v, s) in &shape.x_texts {
                let p = to(x.at(*v), c.text);
                cx.text(p.0, y(p, row), At::Center, 0.0, s, &t);
            }
        }
        let every = shape.fit.every.max(1);
        let plain = dates.is_some();
        for (n, (i, s)) in shape.names.iter().enumerate() {
            if (if plain { n } else { *i }) % every != 0 || s.is_empty() {
                continue;
            }
            let p = to(slots.place(*i), c.text);
            let lines = s.split('\n').count() as f64;
            let turn = shape.fit.turn;
            if flat {
                let (dx, at) = if c.far {
                    (GAP_X, At::Left)
                } else {
                    (-GAP_X, At::Right)
                };
                cx.text(p.0 + dx, p.1 + t.size * 0.1, at, 0.0, s, &t);
            } else if turn == 0.0 {
                cx.text(p.0, y(p, lines * row), At::Center, 0.0, s, &t);
            } else {
                let down = GAP_Y + mid * turn.to_radians().cos();
                let end = (turn < 0.0) != c.far;
                cx.text(
                    p.0,
                    if c.far { p.1 - down } else { p.1 + down },
                    if end { At::Right } else { At::Left },
                    turn,
                    s,
                    &t,
                );
            }
        }
    }
    let seats: Vec<Seat> = all
        .iter()
        .enumerate()
        .map(|(i, v)| value_seat(v.axis, i, shape.x.as_ref(), cat_rev, &slots))
        .collect();
    for (k, v) in all.iter().enumerate() {
        let (s, sc) = (seats[k], &shape.scales[k]);
        // `to` kategoriyi ters çevirir; oturma yeri ise zaten görünen yerdir.
        let on = |c: f64, v: f64| to(if turned { 1.0 - c } else { c }, v);
        if let Some(l) = line_of(v.axis) {
            cx.segment(on(s.line, 0.0), on(s.line, 1.0), &l.code);
            let (major, minor) = v
                .axis
                .map_or((Tick::Out, Tick::None), |a| (a.major, a.minor));
            for x in sc.ticks() {
                let p = on(s.line, sc.at(x));
                ticks(cx, p, major, flat, s.far, 1.0, &l.code);
            }
            if minor != Tick::None {
                for x in sc.minor(v.axis.and_then(|a| a.minor_unit)) {
                    let p = on(s.line, sc.at(x));
                    ticks(cx, p, minor, flat, s.far, 0.6, &l.code);
                }
            }
        }
        if !shown(v.axis) {
            continue;
        }
        let t = style(k);
        let (row, mid) = cx.line(&t);
        for (x, text) in &shape.texts[k] {
            let p = on(s.text, sc.at(*x));
            match (flat, s.far) {
                (false, false) => {
                    cx.text(p.0 - GAP_X, p.1 + t.size * 0.1, At::Right, 0.0, text, &t)
                }
                (false, true) => cx.text(p.0 + GAP_X, p.1 + t.size * 0.1, At::Left, 0.0, text, &t),
                (true, false) => cx.text(p.0, p.1 + GAP_Y + mid, At::Center, 0.0, text, &t),
                (true, true) => {
                    cx.text(p.0, p.1 - GAP_Y - row + mid, At::Center, 0.0, text, &t);
                }
            }
        }
    }

    // Eksen başlıkları, yazıların dışında.
    let mut heads: Vec<(usize, &Title)> = vec![];
    if let Some(h) = cat.and_then(Axis::head) {
        heads.push((if flat { [0, 2] } else { [3, 1] }[usize::from(c.far)], h));
    }
    for (k, v) in all.iter().enumerate() {
        if let Some(h) = v.axis.and_then(Axis::head) {
            heads.push((
                if flat { [3, 1] } else { [0, 2] }[usize::from(seats[k].far)],
                h,
            ));
        }
    }
    for (side, h) in heads {
        let t = &h.style;
        let (row, mid) = cx.line(t);
        let n = h.text.split('\n').count() as f64;
        let wide = h.text.split('\n').map(|l| cx.width(t, l));
        let wide = wide.fold(0.0, f64::max);
        let text = shape.text[side];
        let gap = if side % 2 == 1 { GAP_Y } else { GAP_X };
        let out = if text > 0.0 { text + gap } else { 4.0 };
        let turn = h.turn.unwrap_or(if side % 2 == 1 { 0.0 } else { -90.0 });
        let upright = (45.0..135.0).contains(&turn.rem_euclid(180.0));
        // Kutunun eni ve boyu, sayfadaki duruşuyla.
        let (bw, bh) = if upright {
            (n * row, wide)
        } else {
            (wide, n * row)
        };
        let (mut x, mut y) = match side {
            0 => (x0 - out - 3.8 - bw / 2.0, (y0 + y1) / 2.0),
            2 => (x1 + out + 4.6 + bw / 2.0, (y0 + y1) / 2.0),
            1 => ((x0 + x1) / 2.0, y0 - out - 4.6 - bh / 2.0),
            _ => ((x0 + x1) / 2.0, y1 + out + 4.6 + bh / 2.0),
        };
        if let Some(p) = h.place {
            const INSET: f64 = 3.0;
            let one = |v: Option<f64>, shift: bool, size: f64, auto: f64, half: f64| match v {
                Some(v) if shift => auto + v * size,
                Some(v) => v * size + half + INSET,
                None => auto,
            };
            x = one(p.x, p.shift.0, cx.w, x, bw / 2.0);
            y = one(p.y, p.shift.1, cx.h, y, bh / 2.0);
        }
        let off = mid - row / 2.0;
        if upright {
            x += off;
        } else {
            y += off;
        }
        cx.text(x, y, At::Center, turn, &h.text, t);
    }
    for (x, y, at, s, t) in late {
        cx.text(x, y, at, 0.0, &s, &t);
    }
}

/// Değer ekseninin yeri; ikinci eksen, dosyada yalnız yanı yazılıysa da sağda durur.
fn value_seat(
    a: Option<&Axis>,
    index: usize,
    x: Option<&Scale>,
    reversed: bool,
    slots: &Slots,
) -> Seat {
    let mut s = match x {
        Some(x) => seat(a, x.zero(), x.reversed, |v| x.at(v)),
        None => {
            let low = if reversed { 1.0 } else { 0.0 };
            seat(a, low, reversed, |v| {
                // Kategori sırası birden başlar.
                let c = (v - 1.0) / (slots.count.max(2) - 1) as f64;
                if reversed {
                    1.0 - c
                } else {
                    c
                }
            })
        }
    };
    if index > 0 && a.is_some_and(|a| matches!(a.side, 'r' | 't') && a.cross == Cross::Auto) {
        s = Seat {
            line: 1.0,
            text: 1.0,
            far: true,
        };
    }
    s
}

/// Eksendeki çentik; `down`: yatay eksenin çentiği düşeydir.
fn ticks(cx: &mut Cx, p: (f64, f64), kind: Tick, down: bool, far: bool, k: f64, paint: &str) {
    let (out, inside) = match kind {
        Tick::None => return,
        Tick::Out => (TICK * k, 0.0),
        Tick::In => (0.0, TICK * k),
        Tick::Cross => (TICK * k, TICK * k),
    };
    let sign = if far { -1.0 } else { 1.0 };
    if down {
        cx.segment((p.0, p.1 + out * sign), (p.0, p.1 - inside * sign), paint);
    } else {
        cx.segment((p.0 - out * sign, p.1), (p.0 + inside * sign, p.1), paint);
    }
}

type Late = (f64, f64, At, String, Type);

/// Bir grubun çizildiği ortam.
struct Stage<'a> {
    scale: Scale,
    x: Option<Scale>,
    slots: &'a Slots,
    cats: Option<&'a Vec<String>>,
    to: &'a dyn Fn(f64, f64) -> (f64, f64),
    flat: bool,
    size: (f64, f64),
    blanks: Option<&'a str>,
}

impl Stage<'_> {
    fn group(&self, cx: &mut Cx, g: &Group, points: usize, late: &mut Vec<Late>) {
        let mut up = vec![0.0; points];
        let mut down = vec![0.0; points];
        let sums: Vec<f64> = (0..points)
            .map(|i| {
                let v = g.series.iter().filter_map(|s| *s.vals.get(i)?);
                v.map(f64::abs).sum()
            })
            .collect();
        let part = |i: usize, v: f64| {
            if g.percent && sums[i] > 0.0 {
                v / sums[i]
            } else {
                v
            }
        };
        if let Some(d) = &g.drop {
            for i in (0..points).step_by(points.div_ceil(500)) {
                let Some((_, hi)) = self.reach(g, i) else {
                    continue;
                };
                let c = self.slots.place(self.slots.at[i].unwrap_or(0));
                cx.segment(
                    (self.to)(c, self.scale.zero()),
                    (self.to)(c, self.scale.at(hi)),
                    &d.code,
                );
            }
        }
        for (j, s) in g.series.iter().enumerate() {
            match g.kind {
                Kind::Column | Kind::Bar => {
                    self.bars(cx, g, s, j, points, (&mut up, &mut down), &part, late);
                }
                Kind::Area => self.area(cx, g, s, points, &mut up, &part, late),
                Kind::Bubble => self.bubbles(cx, g, s, late),
                _ => self.line(cx, g, s, points, &mut up, &part, late),
            }
        }
        if let Some(l) = &g.high_low {
            for i in (0..points).step_by(points.div_ceil(500)) {
                if let Some((lo, hi)) = self.reach(g, i) {
                    let c = self.slots.place(self.slots.at[i].unwrap_or(0));
                    cx.segment(
                        (self.to)(c, self.scale.at(lo)),
                        (self.to)(c, self.scale.at(hi)),
                        &l.code,
                    );
                }
            }
        }
        if let (Some(k), Some(a), Some(b)) = (&g.candles, g.series.first(), g.series.last()) {
            let half = self.slots.share() / (1.0 + k.gap) / 2.0;
            for i in (0..points).step_by(points.div_ceil(500)) {
                let get = |s: &Series| s.vals.get(i).copied().flatten();
                let (Some(open), Some(close)) = (get(a), get(b)) else {
                    continue;
                };
                let c = self.slots.place(self.slots.at[i].unwrap_or(0));
                let p = (self.to)(c - half, self.scale.at(open));
                let q = (self.to)(c + half, self.scale.at(close));
                let (f, l) = if close >= open { &k.up } else { &k.down };
                cx.rect(
                    p.0.min(q.0),
                    p.1.min(q.1),
                    (p.0 - q.0).abs(),
                    (p.1 - q.1).abs(),
                    f,
                    l,
                );
            }
        }
    }

    /// Noktadaki en küçük ve en büyük değer.
    fn reach(&self, g: &Group, i: usize) -> Option<(f64, f64)> {
        self.slots.at.get(i).copied().flatten()?;
        let v = g.series.iter().filter_map(|s| *s.vals.get(i)?);
        let (lo, hi) = v.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
        (lo <= hi).then_some((lo, hi))
    }

    fn cat(&self, i: usize) -> &str {
        self.cats.and_then(|c| c.get(i)).map_or("", |c| c)
    }

    #[allow(clippy::too_many_arguments)]
    fn bars(
        &self,
        cx: &mut Cx,
        g: &Group,
        s: &Series,
        j: usize,
        points: usize,
        (up, down): (&mut [f64], &mut [f64]),
        part: &dyn Fn(usize, f64) -> f64,
        late: &mut Vec<Late>,
    ) {
        let sc = &self.scale;
        let m = g.series.len().max(1) as f64;
        let units = if g.stacked {
            1.0
        } else {
            m - (m - 1.0) * g.overlap
        };
        let bar = self.slots.share() / (units + g.gap);
        let shift = if g.stacked {
            0.0
        } else {
            j as f64 * (1.0 - g.overlap)
        };
        let border = s.line.as_ref().map_or("none".into(), |l| l.code.clone());
        for i in (0..points).step_by(points.div_ceil(MAX_POINTS)) {
            let (Some(v), Some(slot)) = (
                s.vals.get(i).copied().flatten(),
                self.slots.at.get(i).copied().flatten(),
            ) else {
                continue;
            };
            let from = slot as f64 / self.slots.count as f64;
            let c0 = from + bar * (g.gap / 2.0 + shift);
            let v2 = part(i, v);
            let (a, b) = if g.stacked {
                let acc = if v2 >= 0.0 { &mut up[i] } else { &mut down[i] };
                let from = *acc;
                *acc += v2;
                (sc.at(from), sc.at(*acc))
            } else {
                (sc.zero(), sc.at(v2))
            };
            let (p, q) = ((self.to)(c0, a), (self.to)(c0 + bar, b));
            cx.rect(
                p.0.min(q.0),
                p.1.min(q.1),
                (p.0 - q.0).abs(),
                (p.1 - q.1).abs(),
                s.paint(i),
                &border,
            );
            let Some((text, t, spot)) = cx.caption(s, i, v, self.cat(i), None) else {
                continue;
            };
            let spot = match spot {
                Spot::Auto if g.stacked => Spot::Center,
                Spot::Auto => Spot::Out,
                k => k,
            };
            // Çubuğun ucundan dışarı ya da içeri; yön değerin işaretidir.
            let (end, dir) = match spot {
                Spot::Center => ((a + b) / 2.0, 0.0),
                Spot::In => (b, -1.0),
                Spot::Base => (a, 1.0),
                _ => (b, 1.0),
            };
            let dir = if (b < a) != (b == a && v < 0.0) {
                -dir
            } else {
                dir
            };
            let mid = (self.to)(c0 + bar / 2.0, end);
            let lines = text.split('\n').count() as f64;
            if self.flat {
                let at = match dir {
                    0.0 => At::Center,
                    d if d > 0.0 => At::Left,
                    _ => At::Right,
                };
                late.push((mid.0 + dir * t.size * 0.5, mid.1, at, text, t));
            } else {
                let off = t.size * (1.0 + (lines - 1.0) * 0.6);
                late.push((mid.0, mid.1 - dir * off, At::Center, text, t));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn area(
        &self,
        cx: &mut Cx,
        g: &Group,
        s: &Series,
        points: usize,
        up: &mut [f64],
        part: &dyn Fn(usize, f64) -> f64,
        late: &mut Vec<Late>,
    ) {
        let sc = &self.scale;
        let mut top = vec![];
        let mut bottom = vec![];
        for i in self.order(points) {
            let Some(slot) = self.slots.at[i] else {
                continue;
            };
            let v = s.vals.get(i).copied().flatten();
            let from = if g.stacked { up[i] } else { 0.0 };
            let to = from + part(i, v.unwrap_or(0.0));
            up[i] = to;
            let c = self.slots.place(slot);
            let base = if g.stacked { sc.at(from) } else { sc.zero() };
            top.push((self.to)(c, sc.at(to)));
            bottom.push((self.to)(c, base));
            if let Some((text, t, _)) = v.and_then(|v| cx.caption(s, i, v, self.cat(i), None)) {
                let p = (self.to)(c, (base + sc.at(to)) / 2.0);
                late.push((p.0, p.1, At::Center, text, t));
            }
        }
        top.extend(bottom.into_iter().rev());
        let border = s.line.as_ref().map_or("none".into(), |l| l.code.clone());
        if top.len() > 2 {
            cx.poly(&top, &s.fill, &border);
        }
    }

    /// Noktaların çizilme sırası: tarih ekseninde tarih sırası. Çok nokta seyreltilir.
    fn order(&self, points: usize) -> Vec<usize> {
        let mut v: Vec<usize> = (0..points.min(self.slots.at.len()))
            .step_by(points.div_ceil(MAX_POINTS))
            .collect();
        if self.slots.at.windows(2).any(|w| w[0] > w[1]) {
            v.sort_by_key(|i| self.slots.at[*i]);
        }
        v
    }

    #[allow(clippy::too_many_arguments)]
    fn line(
        &self,
        cx: &mut Cx,
        g: &Group,
        s: &Series,
        points: usize,
        up: &mut [f64],
        part: &dyn Fn(usize, f64) -> f64,
        late: &mut Vec<Late>,
    ) {
        let sc = &self.scale;
        let mut pts: Vec<(f64, f64)> = vec![];
        let mut marks = vec![];
        let stroke = s.line.as_ref().map(|l| l.code.clone());
        for i in self.order(points) {
            let c = match &self.x {
                Some(x) => {
                    let own = s.xs.get(i).copied().flatten();
                    // Sayı olmayan x'lerin yerine sıra geçer.
                    x.at(own.unwrap_or((i + 1) as f64))
                }
                None => match self.slots.at[i] {
                    Some(k) => self.slots.place(k),
                    None => continue,
                },
            };
            let zero = self.blanks == Some("zero") && i < s.vals.len();
            let v = s.vals.get(i).copied().flatten().or(zero.then_some(0.0));
            let Some(v) = v else {
                // Boş hücre çizgiyi böler.
                if self.blanks != Some("span") {
                    if let Some(l) = &stroke {
                        cx.path(&pts, s.smooth, l);
                    }
                    pts.clear();
                }
                continue;
            };
            let mut v2 = part(i, v);
            if g.stacked {
                up[i] += v2;
                v2 = up[i];
            }
            let p = (self.to)(c, sc.at(v2));
            pts.push(p);
            marks.push(p);
            if let Some((text, t, spot)) = cx.caption(s, i, v, self.cat(i), None) {
                late.push(beside(p, s.mark.as_ref(), spot, text, t));
            }
        }
        if let Some(l) = &stroke {
            cx.path(&pts, s.smooth, l);
        }
        if let Some(m) = &s.mark {
            for p in marks {
                cx.dot(p.0, p.1, m);
            }
        }
    }

    fn bubbles(&self, cx: &mut Cx, g: &Group, s: &Series, late: &mut Vec<Late>) {
        let sizes = g.series.iter().flat_map(|s| s.sizes.iter().flatten());
        let most = sizes.fold(0.0f64, |a, b| a.max(b.abs()));
        let Some(x) = &self.x else { return };
        let border = s.line.as_ref().map_or("none".into(), |l| l.code.clone());
        for (i, v) in s.vals.iter().enumerate().take(MAX_POINTS) {
            let Some(v) = *v else { continue };
            let c = s.xs.get(i).copied().flatten().unwrap_or((i + 1) as f64);
            let size = s.sizes.get(i).copied().flatten().unwrap_or(1.0);
            if size <= 0.0 {
                continue;
            }
            let p = (self.to)(x.at(c), self.scale.at(v));
            let share = if most > 0.0 { size / most } else { 1.0 };
            // En büyük balon, alanın kısa kenarının dörtte biridir.
            let r = self.size.0.min(self.size.1) / 8.0 * share.sqrt();
            let _ = write!(
                cx.out,
                "#place(top + left, dx: {}, dy: {}, circle(radius: {}, fill: {}, stroke: {border}))",
                pt(p.0 - r), pt(p.1 - r), pt(r), s.paint(i)
            );
            if let Some((text, t, spot)) = cx.caption(s, i, v, self.cat(i), None) {
                late.push(beside(p, None, spot, text, t));
            }
        }
    }
}

/// Noktanın yanındaki yazı; kendiliğinden sağda.
fn beside(p: (f64, f64), m: Option<&Mark>, spot: Spot, text: String, t: Type) -> Late {
    let off = m.map_or(0.0, |m| m.size / 2.0);
    let (x, y) = (off + t.size * 0.65, off + t.size * 0.85);
    let (dx, dy, at) = match spot {
        Spot::Center => (0.0, 0.0, At::Center),
        Spot::Top | Spot::Out => (0.0, -y, At::Center),
        Spot::Bottom => (0.0, y, At::Center),
        Spot::Left => (-x, 0.0, At::Right),
        _ => (x, 0.0, At::Left),
    };
    (p.0 + dx, p.1 + dy, at, text, t)
}
