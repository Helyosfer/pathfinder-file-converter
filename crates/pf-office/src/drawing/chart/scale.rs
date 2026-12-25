//! Değer ekseninin ölçeği. Kural Excel'inkidir (Microsoft KB 214075, gerçek Excel görüntüleriyle
//! sınandı): aralık 1, 2 ya da 5'in on katıdır, en çok on tanedir ve yazıları sığacak kadar
//! açıktır; en büyük değerin üstünde eksenin yirmide biri boş kalır.

use super::Axis;

const MAX_TICKS: f64 = 500.0;

/// Eksendeki verinin uçları ve eksenin boyu.
#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    pub lo: f64,
    pub hi: f64,
    /// Uçlar tam sınırdadır (yüzde yığını): boşluk eklenmez.
    pub exact: bool,
    /// Eksenin boyu ve iki yazısı arasında gereken en az uzaklık (punto).
    pub length: f64,
    pub room: f64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Scale {
    /// Logaritmik eksende üs.
    pub min: f64,
    pub max: f64,
    pub unit: f64,
    pub base: Option<f64>,
    pub reversed: bool,
}

/// Dosyada elle verilmiş sınırlar.
#[derive(Clone, Copy, Default)]
struct Fixed {
    min: Option<f64>,
    max: Option<f64>,
    unit: Option<f64>,
}

impl Scale {
    pub fn new(s: Span, a: Option<&Axis>) -> Scale {
        let known = s.lo.is_finite() && s.hi.is_finite() && s.lo <= s.hi;
        let (lo, hi) = if known {
            (s.lo.clamp(-1e300, 1e300), s.hi.clamp(-1e300, 1e300))
        } else {
            (0.0, 1.0)
        };
        let reversed = a.is_some_and(|a| a.reversed);
        let most = (s.length / s.room.max(1.0)).floor().clamp(1.0, 10.0);
        let fixed = a.map_or(Fixed::default(), |a| Fixed {
            min: a.min,
            max: a.max,
            unit: a.unit,
        });
        if let Some(base) = a.and_then(|a| a.log).filter(|_| hi > 0.0) {
            let power = |v: Option<f64>| v.filter(|v| *v > 0.0).map(|v| v.log(base));
            let top = power(fixed.max).unwrap_or(hi.log(base));
            let low = power(fixed.min).unwrap_or(if lo > 0.0 { lo.log(base) } else { 0.0 });
            let min = (low + 1e-9).floor();
            let max = (top - 1e-9).ceil().max(min + 1.0);
            return Scale {
                min,
                max,
                unit: ((max - min) / most).ceil().max(1.0),
                base: Some(base),
                reversed,
            };
        }
        let (min, max, unit) = if hi <= 0.0 && lo < 0.0 {
            // Bütün değerler eksi: aynı kural, ters yönde.
            let turned = Fixed {
                min: fixed.max.map(|v| -v),
                max: fixed.min.map(|v| -v),
                unit: fixed.unit,
            };
            let (a, b, u) = limits(-hi, -lo, turned, s.exact, most);
            (-b, -a, u)
        } else {
            limits(lo, hi, fixed, s.exact, most)
        };
        Scale {
            min,
            max,
            unit,
            base: None,
            reversed,
        }
    }

    /// 0–1; eksenin dışındaki değer kenarın az ötesinde kalır.
    pub fn at(&self, v: f64) -> f64 {
        let v = self.base.map_or(v, |b| v.max(1e-300).log(b));
        let t = ((v - self.min) / (self.max - self.min)).clamp(-0.02, 1.02);
        if self.reversed {
            1.0 - t
        } else {
            t
        }
    }

    pub fn ticks(&self) -> Vec<f64> {
        self.steps(self.unit)
    }

    fn steps(&self, unit: f64) -> Vec<f64> {
        let n = ((self.max - self.min) / unit + 1e-6)
            .floor()
            .clamp(0.0, MAX_TICKS) as usize;
        (0..=n)
            .map(|i| {
                let v = self.min + unit * i as f64;
                let v = if v.abs() < unit * 1e-9 { 0.0 } else { v };
                self.base.map_or(v, |b| b.powf(v))
            })
            .collect()
    }

    /// Ara çizgiler; aralık verilmemişse Excel gibi beşe bölünür.
    pub fn minor(&self, unit: Option<f64>) -> Vec<f64> {
        match self.base {
            Some(_) => vec![],
            None => self.steps(
                unit.filter(|u| *u > 0.0 && (self.max - self.min) / u <= MAX_TICKS)
                    .unwrap_or(self.unit / 5.0),
            ),
        }
    }

    /// Karşı eksenin kestiği yer: sıfır, sıfır eksende yoksa ona en yakın uç.
    pub fn zero(&self) -> f64 {
        match self.base {
            Some(b) => self.at(b.powf(self.min)),
            None => self.at(0f64.clamp(self.min, self.max)),
        }
    }
}

/// En az biri artı (ya da sıfır) olan değerler için eksenin iki ucu ve aralığı.
fn limits(lo: f64, hi: f64, fixed: Fixed, exact: bool, most: f64) -> (f64, f64, f64) {
    let mut low = fixed.min.unwrap_or(lo);
    if fixed.min.is_none() && lo > 0.0 {
        // Değerler birbirine altıda birden yakınsa eksen sıfırdan başlamaz.
        low = if lo == hi || lo < hi * 5.0 / 6.0 {
            0.0
        } else {
            lo - (hi - lo) / 2.0
        };
    }
    let mut high = fixed.max.unwrap_or(hi);
    if high <= low {
        match (fixed.min, fixed.max) {
            (None, Some(_)) => low = if high == 0.0 { -1.0 } else { high - high.abs() },
            _ => high = if low == 0.0 { 1.0 } else { low + low.abs() },
        }
    } else if !exact {
        let head = (high - low) / 20.0;
        if fixed.max.is_none() && hi > 0.0 {
            high += head;
        }
        if fixed.min.is_none() && lo < 0.0 {
            low -= head;
        }
    }
    let fit = |u: f64| {
        let min = fixed.min.unwrap_or_else(|| (low / u + 1e-9).floor() * u);
        let max = fixed.max.unwrap_or_else(|| (high / u - 1e-9).ceil() * u);
        (min, if max > min { max } else { min + u })
    };
    let span = (high - low).max(1e-290);
    if let Some(u) = fixed.unit.filter(|u| *u > 0.0 && span / u <= MAX_TICKS) {
        let (a, b) = fit(u);
        return (a, b, u);
    }
    let mut power = 10f64.powf((span / most).log10().floor());
    for _ in 0..4 {
        for k in [1.0, 2.0, 5.0] {
            let (a, b) = fit(k * power);
            if (b - a) / (k * power) <= most + 1e-6 {
                return (a, b, k * power);
            }
        }
        power *= 10.0;
    }
    let (a, b) = fit(power);
    (a, b, power)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 punto Calibri'nin düşey ekseni; `length` punto boyunda.
    fn upright(lo: f64, hi: f64, length: f64) -> (f64, f64, f64) {
        axis(lo, hi, length, 12.94, false)
    }

    fn axis(lo: f64, hi: f64, length: f64, room: f64, exact: bool) -> (f64, f64, f64) {
        let s = Span {
            lo,
            hi,
            exact,
            length,
            room,
        };
        let s = Scale::new(s, None);
        (s.min, s.max, s.unit)
    }

    /// Beklenenler Excel'in kendi çizdiği grafiklerden okundu (XlsxWriter belgelerindeki ekran
    /// görüntüleri); boylar aynı görüntülerden ölçüldü.
    #[test]
    fn limits_are_the_ones_excel_draws() {
        // Düşey: başlıklı ve eksen başlıklı grafikte 115,7 punto, sade grafikte 175.
        assert_eq!(upright(10.0, 70.0, 115.7), (0.0, 80.0, 10.0));
        assert_eq!(upright(30.0, 80.0, 115.7), (0.0, 100.0, 20.0));
        assert_eq!(upright(10.0, 50.0, 115.7), (0.0, 60.0, 10.0));
        assert_eq!(upright(40.0, 120.0, 115.7), (0.0, 140.0, 20.0));
        assert_eq!(upright(1.0, 15.0, 175.0), (0.0, 16.0, 2.0));
        assert_eq!(upright(6.0, 43.0, 150.0), (0.0, 50.0, 5.0));
        assert_eq!(upright(10.0, 40.0, 140.0), (0.0, 45.0, 5.0));
        assert_eq!(upright(200.0, 8000.0, 155.0), (0.0, 9000.0, 1000.0));
        assert_eq!(upright(16.0, 27.0, 83.0), (0.0, 30.0, 5.0));
        // Yatay: 34,8 puntoluk aralık yetiyor, 33,2 puntoluk yetmiyor.
        assert_eq!(axis(2.0, 7.0, 278.1, 33.3, false), (0.0, 8.0, 1.0));
        assert_eq!(axis(1.0, 15.0, 265.8, 33.3, false), (0.0, 20.0, 5.0));
        // Yüzde yığını tam yüzde biter.
        assert_eq!(axis(0.0, 1.0, 115.7, 12.94, true), (0.0, 1.0, 0.2));
    }

    #[test]
    fn narrow_and_negative_ranges() {
        // Dar aralık sıfırdan başlamaz.
        assert_eq!(upright(1000.0, 1010.0, 175.0), (994.0, 1012.0, 2.0));
        assert_eq!(upright(-1010.0, -1000.0, 175.0), (-1012.0, -994.0, 2.0));
        assert_eq!(upright(-3.0, 7.0, 175.0), (-4.0, 8.0, 2.0));
        assert_eq!(upright(-3.0, 0.0, 175.0), (-3.5, 0.0, 0.5));
        assert_eq!(upright(0.0, 0.0, 175.0), (0.0, 1.0, 0.1));
        assert_eq!(upright(5.0, 5.0, 175.0), (0.0, 6.0, 1.0));
    }

    #[test]
    fn absurd_values_still_give_a_scale() {
        for (a, b) in [
            (f64::MAX, f64::MIN),
            (f64::MIN, f64::MAX),
            (f64::NAN, 1.0),
            (-2.0, -2.0),
            (1e300, 1e300),
            (0.0, 1e-300),
            (-1e-305, 1e-305),
            (1e9, 1e9 + 1e-7),
        ] {
            for (length, room) in [(175.0, 13.4), (0.0, 13.4), (5.0, 1e9), (-3.0, 0.0)] {
                let s = Span {
                    lo: a,
                    hi: b,
                    exact: false,
                    length,
                    room,
                };
                let s = Scale::new(s, None);
                assert!(
                    s.max > s.min && s.unit > 0.0 && s.ticks().len() < 502 && s.at(1.0).is_finite(),
                    "{a} {b} {s:?}"
                );
                assert!(s.minor(None).len() < 502);
            }
        }
    }
}
