//! Pasta, halka ve radar.

use std::f64::consts::PI;

use super::scale::{Scale, Span};
use super::*;

/// `t`: turun payı, tepeden saat yönünde.
fn on_circle(c: (f64, f64), t: f64, r: f64) -> (f64, f64) {
    let a = 2.0 * PI * t - PI / 2.0;
    (c.0 + r * a.cos(), c.1 + r * a.sin())
}

/// Çizimin yeri: yanlarda yazı olmadığı için boşluk her yandan aynıdır.
fn inside(field: &Field) -> [f64; 4] {
    let (r, f) = (field.rect, field.free);
    [r[0] + f[0], r[1] + f[1], r[2] - f[2], r[3] - f[3]]
}

pub(super) fn pie(cx: &mut Cx, g: &Group, field: &Field) {
    let [x0, y0, x1, y1] = inside(field);
    let c = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let ring = g.kind == Kind::Doughnut;
    let rings = if ring { g.series.len().max(1) } else { 1 };
    let total_of = |s: &Series| s.vals.iter().flatten().map(|v| v.abs()).sum::<f64>();
    // Dışarıdaki yazılara yer açılır.
    let mut air = 0.0f64;
    if !ring && !field.exact {
        let s = &g.series[0];
        let total = total_of(s).max(1e-300);
        for (i, v) in s.vals.iter().enumerate().take(MAX_POINTS) {
            let Some(v) = v.filter(|v| *v != 0.0) else {
                continue;
            };
            let cat = s.cats.get(i).map_or("", |c| c);
            if let Some((_, t, spot)) = cx.caption(s, i, v, cat, Some(v.abs() / total)) {
                if spot == Spot::Out {
                    air = air.max(t.size * 1.6);
                }
            }
        }
    }
    let radius = ((x1 - x0).min(y1 - y0) / 2.0 - air).max(4.0);
    let hole = if ring { g.hole } else { 0.0 };
    for (k, s) in g.series.iter().take(rings).enumerate() {
        let r0 = radius * (hole + (1.0 - hole) * k as f64 / rings as f64);
        let r1 = radius * (hole + (1.0 - hole) * (k + 1) as f64 / rings as f64);
        let total = total_of(s);
        if total <= 0.0 || !total.is_finite() {
            continue;
        }
        let border = s.line.as_ref().map_or("none".into(), |l| l.code.clone());
        let mut at = g.first_angle / 360.0;
        for (i, v) in s.vals.iter().enumerate().take(MAX_POINTS) {
            let v = v.unwrap_or(0.0);
            let part = v.abs() / total;
            if part <= 0.0 {
                continue;
            }
            let steps = (part * 120.0).ceil().max(1.0) as usize;
            let arc = |r: f64| {
                (0..=steps).map(move |j| on_circle(c, at + part * j as f64 / steps as f64, r))
            };
            let mut pts: Vec<_> = arc(r1).collect();
            if r0 > 0.0 {
                let mut back: Vec<_> = arc(r0).collect();
                back.reverse();
                pts.extend(back);
            } else {
                pts.push(c);
            }
            cx.poly(&pts, s.paint(i), &border);
            let cat = s.cats.get(i).map_or("", |c| c);
            if let Some((text, t, spot)) = cx.caption(s, i, v, cat, Some(part)) {
                caption(cx, c, at + part / 2.0, part, (r0, r1), ring, text, &t, spot);
            }
            at += part;
        }
    }
}

/// Dilimin yazısı. Kendiliğinden yer: dilime sığıyorsa içeride, kenara yakın; yoksa dışarıda.
#[allow(clippy::too_many_arguments)]
fn caption(
    cx: &mut Cx,
    c: (f64, f64),
    mid: f64,
    part: f64,
    (r0, r1): (f64, f64),
    ring: bool,
    text: String,
    t: &Type,
    spot: Spot,
) {
    let wide = text.split('\n').map(|l| cx.width(t, l));
    let wide = wide.fold(0.0, f64::max);
    let tall = text.split('\n').count() as f64 * cx.line(t).0;
    let half = wide.hypot(tall) / 2.0;
    let spot = match spot {
        _ if ring => Spot::Center,
        Spot::Auto => {
            let chord = 2.0 * (r1 - half) * (part.min(0.5) * PI).sin();
            if r1 > 2.0 * half && chord >= wide.min(half * 2.0) {
                Spot::In
            } else {
                Spot::Out
            }
        }
        k => k,
    };
    let p = match spot {
        Spot::Center => on_circle(c, mid, (r0 + r1) / 2.0),
        Spot::In | Spot::Base => on_circle(c, mid, (r1 - half - 1.0).max(r1 * 0.4)),
        _ => {
            // Yazı kutusu daireye değmeyecek kadar dışarı kayar.
            let edge = on_circle(c, mid, r1 + t.size * 0.35);
            let (dx, dy) = ((edge.0 - c.0) / r1.max(1.0), (edge.1 - c.1) / r1.max(1.0));
            (
                edge.0 + dx.clamp(-1.0, 1.0) * wide / 2.0,
                edge.1 + dy.clamp(-1.0, 1.0) * tall / 2.0,
            )
        }
    };
    cx.text(p.0, p.1, At::Center, 0.0, &text, t);
}

pub(super) fn radar(cx: &mut Cx, g: &Group, axes: &[Axis], field: &Field) {
    let n = g.series.iter().map(|s| s.vals.len()).max();
    let n = n.unwrap_or(0).min(360);
    if n < 2 {
        return;
    }
    let [x0, y0, x1, y1] = inside(field);
    let t = cx.base.clone();
    let row = cx.line(&t).0;
    // Köşe yazıları dairenin çevresindedir.
    let (top, bottom) = (y0 - row / 2.0, y1 + (FREE - FOOT).min(field.free[3]));
    let c = ((x0 + x1) / 2.0, (top + bottom) / 2.0);
    let cats = &g.series[0].cats;
    let wide = cats.iter().take(n).map(|s| cx.width(&t, s));
    let wide = wide.fold(0.0, f64::max);
    let r = ((bottom - top) / 2.0 - row - 2.8)
        .min((x1 - x0) / 2.0 - wide)
        .max(4.0);
    let vals = g.series.iter().flat_map(|s| s.vals.iter().flatten());
    let (lo, hi) = vals.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    let axis = axes.iter().find(|a| a.value);
    let sc = Scale::new(
        Span {
            lo,
            hi,
            exact: false,
            length: r,
            room: row * 1.06,
        },
        axis,
    );
    let on = |i: usize, v: f64| on_circle(c, i as f64 / n as f64, r * v);
    let grid = match axis {
        Some(a) => a.grid.as_ref().map(|g| g.code.clone()),
        None => Some(format!("0.75pt + {GREY}")),
    };
    if let Some(l) = &grid {
        for v in sc.ticks() {
            let pts: Vec<_> = (0..n).map(|i| on(i, sc.at(v))).collect();
            cx.poly(&pts, "none", l);
        }
    }
    if let Some(l) = axis.map_or(Some(format!("0.75pt + {GREY}")), |a| {
        a.line
            .as_ref()
            .filter(|_| !a.deleted)
            .map(|l| l.code.clone())
    }) {
        for i in 0..n {
            cx.segment(c, on(i, 1.0), &l);
        }
    }
    for s in &g.series {
        let pts: Vec<_> = (0..n)
            .map(|i| on(i, sc.at(s.vals.get(i).copied().flatten().unwrap_or(0.0))))
            .collect();
        let l = s.line.as_ref().map_or("none", |l| &l.code).to_owned();
        if g.filled {
            cx.poly(&pts, &s.fill, "none");
        } else {
            cx.poly(&pts, "none", &l);
        }
        if let Some(m) = s.mark.as_ref().filter(|_| !g.filled) {
            for p in pts {
                cx.dot(p.0, p.1, m);
            }
        }
    }
    if axis.is_none_or(Axis::shown) {
        let own = &g.series[0].code;
        let code = axis.and_then(|a| a.code.as_ref()).unwrap_or(own).clone();
        let style = axis.map_or(t.clone(), |a| a.style.clone());
        for v in sc.ticks() {
            let s = cx.show(v, &code);
            let y = c.1 - r * sc.at(v) + style.size * 0.1;
            cx.text(c.0 - style.size, y, At::Right, 0.0, &s, &style);
        }
    }
    let style = axes.iter().find(|a| !a.value);
    let style = style.map_or(t, |a| a.style.clone());
    let cats = cats.clone();
    for (i, s) in cats.iter().enumerate().take(n) {
        let away = 1.0 + style.size * 0.85 / r;
        let p = on(i, away);
        let side = if (p.0 - c.0).abs() < 5.0 {
            At::Center
        } else if p.0 > c.0 {
            At::Left
        } else {
            At::Right
        };
        cx.text(p.0, p.1 + style.size * 0.1, side, 0.0, s, &style);
    }
}
