//! Koşullu biçimin simgeleri. Çizim vektördür; ölçüler simgenin kenarına oranladır.

use std::fmt::Write;

use crate::typeset::pt;

const GREEN: &str = "5BA55B";
const YELLOW: &str = "EFB73E";
const RED: &str = "D65532";
const PINK: &str = "E8A79A";
const GREY: &str = "808080";
const BLACK: &str = "3F3F3F";
const BLUE: &str = "4472C4";
const PALE: &str = "D9D9D9";

/// Takımdaki simge sayısı; bilinmeyen takım `None`.
pub(super) fn count(set: &str) -> Option<usize> {
    const SETS: [&str; 20] = [
        "3Arrows",
        "3ArrowsGray",
        "3Flags",
        "3TrafficLights1",
        "3TrafficLights2",
        "3Signs",
        "3Symbols",
        "3Symbols2",
        "3Stars",
        "3Triangles",
        "4Arrows",
        "4ArrowsGray",
        "4RedToBlack",
        "4Rating",
        "4TrafficLights",
        "5Arrows",
        "5ArrowsGray",
        "5Rating",
        "5Quarters",
        "5Boxes",
    ];
    let known = SETS.contains(&set);
    known.then(|| usize::from(set.as_bytes()[0] - b'0'))
}

struct Pen {
    out: String,
    side: f64,
}

impl Pen {
    fn poly(&mut self, pts: &[(f64, f64)], fill: &str) {
        let l: Vec<_> = pts
            .iter()
            .map(|p| format!("({}, {})", pt(p.0 * self.side), pt(p.1 * self.side)))
            .collect();
        let _ = write!(
            self.out,
            "#place(top + left, polygon(fill: rgb(\"#{fill}\"), stroke: none, {}))",
            l.join(", ")
        );
    }

    fn line(&mut self, pts: &[(f64, f64)], wide: f64, color: &str) {
        let at = |p: &(f64, f64)| format!("({}, {})", pt(p.0 * self.side), pt(p.1 * self.side));
        let mut c = format!("curve.move({})", at(&pts[0]));
        for p in &pts[1..] {
            let _ = write!(c, ", curve.line({})", at(p));
        }
        let _ = write!(
            self.out,
            "#place(top + left, curve(stroke: (paint: rgb(\"#{color}\"), thickness: {}, cap: \"round\", join: \"round\"), {c}))",
            pt(wide * self.side)
        );
    }

    /// Daire; `edge` verilirse çevresi çizilir.
    fn disc(&mut self, r: f64, fill: &str, edge: Option<&str>) {
        let line = edge.map_or("none".to_owned(), |c| {
            format!("{} + rgb(\"#{c}\")", pt(0.06 * self.side))
        });
        let _ = write!(
            self.out,
            "#place(top + left, dx: {0}, dy: {0}, circle(radius: {1}, fill: rgb(\"#{fill}\"), stroke: {line}))",
            pt((0.5 - r) * self.side),
            pt(r * self.side)
        );
    }

    /// Ok; `turn` yukarıdan saat yönünde derece.
    fn arrow(&mut self, turn: f64, fill: &str) {
        const UP: [(f64, f64); 7] = [
            (0.5, 0.06),
            (0.94, 0.5),
            (0.69, 0.5),
            (0.69, 0.94),
            (0.31, 0.94),
            (0.31, 0.5),
            (0.06, 0.5),
        ];
        let (sin, cos) = turn.to_radians().sin_cos();
        let pts = UP.map(|(x, y)| {
            let (x, y) = (x - 0.5, y - 0.5);
            (0.5 + x * cos - y * sin, 0.5 + x * sin + y * cos)
        });
        self.poly(&pts, fill);
    }

    fn mark(&mut self, i: usize, k: f64, color: &str) {
        let at = |x: f64, y: f64| (0.5 + (x - 0.5) * k, 0.5 + (y - 0.5) * k);
        let wide = 0.16 * k;
        match i {
            0 => {
                self.line(&[at(0.15, 0.15), at(0.85, 0.85)], wide, color);
                self.line(&[at(0.85, 0.15), at(0.15, 0.85)], wide, color);
            }
            1 => {
                self.line(&[at(0.5, 0.05), at(0.5, 0.6)], wide, color);
                self.line(&[at(0.5, 0.92), at(0.5, 0.921)], wide * 1.1, color);
            }
            _ => self.line(&[at(0.1, 0.55), at(0.4, 0.85), at(0.9, 0.15)], wide, color),
        }
    }

    /// Dolgulu dilimler: `share` turun payı, tepeden saat yönünde.
    fn slice(&mut self, share: f64, fill: &str) {
        let n = 40;
        let mut pts = vec![(0.5, 0.5)];
        pts.extend((0..=n).map(|j| {
            let a = std::f64::consts::TAU * share * f64::from(j) / f64::from(n);
            (0.5 + 0.42 * a.sin(), 0.5 - 0.42 * a.cos())
        }));
        self.poly(&pts, fill);
    }
}

/// Takımın `i`. simgesi (0 en düşük), `side` puntoluk kare içinde.
pub(super) fn icon(set: &str, i: usize, side: f64) -> String {
    let mut p = Pen {
        out: String::new(),
        side,
    };
    let three = [RED, YELLOW, GREEN][i.min(2)];
    match set {
        "3Arrows" => p.arrow([180.0, 90.0, 0.0][i.min(2)], three),
        "3ArrowsGray" => p.arrow([180.0, 90.0, 0.0][i.min(2)], GREY),
        "4Arrows" | "4ArrowsGray" => {
            let paint = [RED, YELLOW, YELLOW, GREEN][i.min(3)];
            let paint = if set == "4Arrows" { paint } else { GREY };
            p.arrow([180.0, 135.0, 45.0, 0.0][i.min(3)], paint);
        }
        "5Arrows" | "5ArrowsGray" => {
            let paint = [RED, YELLOW, YELLOW, YELLOW, GREEN][i.min(4)];
            let paint = if set == "5Arrows" { paint } else { GREY };
            p.arrow([180.0, 135.0, 90.0, 45.0, 0.0][i.min(4)], paint);
        }
        "3TrafficLights1" => p.disc(0.42, three, None),
        "3TrafficLights2" => {
            p.poly(
                &[(0.04, 0.04), (0.96, 0.04), (0.96, 0.96), (0.04, 0.96)],
                BLACK,
            );
            p.disc(0.34, three, None);
        }
        "4TrafficLights" => p.disc(0.42, [BLACK, RED, YELLOW, GREEN][i.min(3)], None),
        "4RedToBlack" => p.disc(0.42, [BLACK, GREY, PINK, RED][i.min(3)], None),
        "3Signs" => match i {
            0 => p.poly(&[(0.5, 0.04), (0.96, 0.5), (0.5, 0.96), (0.04, 0.5)], RED),
            1 => p.poly(&[(0.5, 0.06), (0.97, 0.92), (0.03, 0.92)], YELLOW),
            _ => p.disc(0.42, GREEN, None),
        },
        "3Symbols" => {
            p.disc(0.46, three, None);
            p.mark(i, 0.52, "FFFFFF");
        }
        "3Symbols2" => p.mark(i, 0.86, three),
        "3Flags" => {
            p.line(&[(0.2, 0.08), (0.2, 0.95)], 0.08, GREY);
            p.poly(&[(0.24, 0.08), (0.92, 0.32), (0.24, 0.58)], three);
        }
        "3Stars" => {
            let star: Vec<(f64, f64)> = (0..10)
                .map(|j| {
                    let r = if j % 2 == 0 { 0.48 } else { 0.2 };
                    let a = std::f64::consts::PI * f64::from(j) / 5.0;
                    (0.5 + r * a.sin(), 0.52 - r * a.cos())
                })
                .collect();
            p.poly(&star, if i >= 2 { YELLOW } else { PALE });
            if i == 1 {
                // Sol yarısı dolu yıldız.
                let mut half: Vec<_> = star[5..].to_vec();
                half.insert(0, (0.5, 0.52 + 0.2));
                half.push(star[0]);
                p.poly(&half, YELLOW);
            }
        }
        "3Triangles" => match i {
            0 => p.poly(&[(0.08, 0.25), (0.92, 0.25), (0.5, 0.8)], RED),
            1 => p.poly(&[(0.1, 0.4), (0.9, 0.4), (0.9, 0.62), (0.1, 0.62)], YELLOW),
            _ => p.poly(&[(0.08, 0.75), (0.92, 0.75), (0.5, 0.2)], GREEN),
        },
        "4Rating" | "5Rating" => {
            // Dört çubuk; beşlide en düşük simgede hiçbiri dolu değildir.
            let full = if set == "4Rating" { i + 1 } else { i };
            for j in 0..4 {
                let x = 0.05 + 0.24 * j as f64;
                let y = 0.72 - 0.2 * j as f64;
                let paint = if j < full { BLUE } else { PALE };
                p.poly(&[(x, y), (x + 0.18, y), (x + 0.18, 0.95), (x, 0.95)], paint);
            }
        }
        "5Quarters" => {
            p.disc(0.42, "FFFFFF", Some(BLACK));
            if i > 0 {
                p.slice(i.min(4) as f64 / 4.0, BLACK);
            }
        }
        _ => {
            for j in 0..4 {
                let (x, y) = (0.06 + 0.46 * (j % 2) as f64, 0.52 - 0.46 * (j / 2) as f64);
                let paint = if j < i { BLUE } else { PALE };
                p.poly(
                    &[(x, y), (x + 0.42, y), (x + 0.42, y + 0.42), (x, y + 0.42)],
                    paint,
                );
            }
        }
    }
    p.out
}
