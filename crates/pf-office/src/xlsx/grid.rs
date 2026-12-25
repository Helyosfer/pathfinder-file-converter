//! Hücrelerin kâğıttaki ölçüleri. Excel satır, sütun ve yazıyı 600 dpi'lık yazıcı noktalarına
//! oturtur; ekrandaki oran kâğıtta aynen kalmaz. Buradaki sayılar Excel 2013, 2016 ve 365'in
//! kendi ürettiği PDF'lerden ölçüldü.

use super::styles::FontStyle;
use super::text::Env;
use super::Sheet;
use crate::Cells;

/// Yazıcının noktası, punto.
pub(super) const DOT: f64 = 72.0 / 600.0;
/// Hücre çizgisine ayrılan yer.
const LINE: f64 = 8.0 * DOT;
/// Belgenin kaydedilmiş olabileceği ekranlar (dpi). Ekran, hem satırları hem sütunları belirler:
/// Calibri 11'de varsayılan satır %125'te 14,4, %150'de 14,5, %200'de 14,25 puntodur ama kâğıtta
/// hep aynıdır.
const SCREENS: [f64; 8] = [96.0, 120.0, 144.0, 168.0, 192.0, 216.0, 240.0, 288.0];

pub(super) struct Grid {
    pub like: Cells,
    /// Rakam genişliği: sütun genişliğinin birimi.
    pub digit: f64,
    /// Belgenin varsayılan yazı tipindeki satır: 96 dpi ekranda ve kâğıtta.
    pub line: f64,
    printed: f64,
    /// Yazının sol ve sağ kenardan uzaklığı.
    pub pad: (f64, f64),
    base: FontStyle,
    em: f64,
    /// Doğu Asya yazı tipi.
    east: bool,
}

/// Bir çalışma sayfasının kaydedildiği ekran.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Screen {
    /// Ekran puntosundan kâğıt puntosuna: enine ve boyuna.
    pub wide: f64,
    pub tall: f64,
    /// Varsayılan sütunun karakter sayısını veren çözünürlük.
    dpi: f64,
}

/// Noktaya oturan uzunluk.
fn dots(v: f64) -> f64 {
    (v / DOT).round() * DOT
}

impl Grid {
    pub fn new(env: &Env, base: FontStyle, like: Cells) -> Self {
        let face = env.face(&base.name);
        let em = face.digit;
        let digit = match like {
            Cells::Excel => (em * (base.size / DOT).round()).round().max(1.0) * DOT,
            // Tam twip'e iner.
            Cells::LibreOffice => ((em * base.size * 20.0 + 1e-6).floor().max(1.0)) / 20.0,
        };
        let pad = match like {
            // Rakamın dörtte biri; solda ayrıca hücre çizgisi.
            Cells::Excel => {
                let pad = (digit / DOT / 4.0).ceil() * DOT;
                (LINE + pad, pad)
            }
            Cells::LibreOffice => (1.0, 1.0),
        };
        Grid {
            like,
            digit,
            line: env.line(&base),
            printed: env.printed_line(&base),
            pad,
            base,
            em,
            east: face.east,
        }
    }

    pub fn excel(&self) -> bool {
        self.like == Cells::Excel
    }

    /// Sayfanın kaydedildiği ekran: sütun genişlikleri o ekranda tam pikseldir. Birden çoğu
    /// uyuyorsa varsayılan satırı da uyan, o da yoksa 96 dpi seçilir.
    pub fn screen(&self, env: &Env, sh: &Sheet) -> Screen {
        if !self.excel() {
            return Screen {
                wide: 1.0,
                tall: 1.0,
                dpi: 96.0,
            };
        }
        let widths = sh.cols.iter().filter_map(|c| c.width);
        let widths: Vec<f64> = widths.chain(sh.default_width).take(200).collect();
        let fits = |dpi: f64| {
            let digit = self.pixels(dpi);
            // Dosyadaki genişlik 1/256 karaktere aşağı yuvarlanmıştır.
            widths.iter().all(|w| {
                let away = (w * digit).ceil() - w * digit;
                away <= digit / 256.0 + 0.002
            })
        };
        let list: Vec<f64> = SCREENS.into_iter().filter(|d| fits(*d)).collect();
        let row = sh.default_height.filter(|_| !sh.default_fixed);
        let dpi = row
            .and_then(|h| {
                // Varsayılan satır, bütün sayfaya verilen başka bir yazı tipinin de olabilir (Calibri
                // 11'de 14): %200'ün üstündeki ekran, genişlikler daha küçüğünü elemedikçe seçilmez.
                let near = |d: &&f64| {
                    let likely = **d <= 192.0 || Some(*d) == list.first();
                    likely && (env.line_at(&self.base, **d) - h).abs() < 0.03
                };
                list.iter().find(near)
            })
            .or(list.first())
            .copied()
            .unwrap_or(96.0);
        Screen {
            wide: self.digit / (self.pixels(dpi) * 72.0 / dpi),
            tall: self.printed / env.line_at(&self.base, dpi),
            dpi,
        }
    }

    /// Rakamın ekrandaki pikselleri. Rakamı yarım em olan yazı tiplerinde tek sayılı boy yarım
    /// piksel verir: Windows onu Times'ta aşağı (10 punto → 6), Doğu Asya'nınkilerde yukarı
    /// (11 punto → 8) yuvarlar.
    fn pixels(&self, dpi: f64) -> f64 {
        let tall = self.base.size * dpi / 72.0;
        let wide = match (self.em - 0.5).abs() < 0.001 {
            true if self.east => (tall.round() / 2.0).ceil(),
            true => (tall.round() / 2.0).floor(),
            false => (self.em * tall).round(),
        };
        wide.max(1.0)
    }

    /// `chars` karakterlik sütun. Genişlik önce kaydedenin ekranında tam piksele oturur.
    pub fn column(&self, chars: f64, screen: Screen) -> f64 {
        match self.like {
            Cells::Excel => {
                let digit = self.pixels(screen.dpi);
                dots((chars * digit + 0.49).floor() / digit * self.digit)
            }
            Cells::LibreOffice => (chars * self.digit * 20.0).round() / 20.0,
        }
    }

    /// Genişliği hiç söylenmemiş sütun: `base` karakter ve hücre boşluğu, sekiz pikselin katına
    /// çıkar.
    pub fn default_column(&self, base: f64, screen: Screen) -> f64 {
        match self.like {
            Cells::Excel => {
                let digit = self.pixels(screen.dpi);
                let pad = 2.0 * (digit / 4.0).ceil() + 1.0;
                let pixels = ((base * digit + pad) / 8.0).ceil() * 8.0;
                self.column(pixels / digit, screen)
            }
            Cells::LibreOffice => ((base * self.digit + 3.75) * 20.0).round() / 20.0,
        }
    }

    /// Dosyadaki satır yüksekliğinin kâğıttaki karşılığı.
    pub fn row(&self, height: f64, screen: Screen) -> f64 {
        match self.like {
            Cells::Excel => dots(height * screen.tall),
            Cells::LibreOffice => super::down(height),
        }
    }

    /// Ölçeklenmiş uzunluk: Excel ölçekten sonra da noktaya oturtur.
    pub fn scaled(&self, v: f64, k: f64) -> f64 {
        if self.excel() && k != 1.0 {
            dots(v * k)
        } else {
            v * k
        }
    }

    /// Sayfanın son satırından ve sütunundan sonraki çizginin yeri; ölçekle küçülmez.
    pub fn edge(&self) -> f64 {
        if self.excel() {
            LINE
        } else {
            0.0
        }
    }

    /// Yazının sol ve sağ kenardan uzaklığı, `k` ölçekli kâğıtta. Hücre çizgisinin payı ölçekle
    /// küçülmez. Satırlara bölünen yazıya, Excel'in sütun genişliğindeki pay kalır: iki yanda rakamın
    /// dörtte biri ve bir ekran pikseli (430 hücrenin satır sonlarından; ikisi dışında hepsi uyuyor).
    pub fn sides(&self, wraps: bool, k: f64) -> (f64, f64) {
        if !self.excel() {
            return (self.pad.0 * k, self.pad.1 * k);
        }
        let pad = (self.digit / DOT * k / 4.0).ceil() * DOT;
        (LINE + pad, if wraps { pad - 2.0 * DOT } else { pad })
    }

    /// Yazının hücrenin üstünden ve altından uzaklığı, `k` ölçekli kâğıtta. Satırın kutusu ölçekle
    /// küçülür ama yazı kutunun hep sekiz nokta altından başlar: küçük ölçekte aşağı kayar.
    pub fn gap(&self, k: f64) -> (f64, f64) {
        match self.like {
            Cells::Excel => (LINE, 10.0 * DOT * k - LINE),
            Cells::LibreOffice => (self.pad.0 * k, self.pad.1 * k),
        }
    }

    /// Düşey ortalanan yazının ortaya göre kayması.
    pub fn sink(&self, k: f64) -> f64 {
        if self.excel() {
            LINE * (1.0 - k / 2.0)
        } else {
            0.0
        }
    }

    /// Çizgilerin hücre sınırına göre kayması: Excel çizgiyi sınırın sağına ve altına çizer.
    pub fn drop(&self) -> f64 {
        if self.excel() {
            LINE / 2.0
        } else {
            0.0
        }
    }

    /// Üst ve alt bilginin sol ve sağ kenardan uzaklığı. Kenar boşluklarına bağlı değilse (`free`)
    /// Excel onu kâğıdın kenarından 0,75 inç içeriye koyar.
    pub fn banner(&self, free: bool, left: f64, right: f64) -> (f64, f64) {
        match (self.like, free) {
            (Cells::Excel, true) => (54.96, 54.96),
            _ => (left, right),
        }
    }

    /// Yazının çizilen boyu (Calibri 11 → 11,04).
    pub fn font(&self, size: f64) -> f64 {
        if self.excel() {
            dots(size).max(DOT)
        } else {
            size
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Locale;

    /// Ölçüler gerçek Excel PDF'lerinden: Calibri 11'de 24,6 karakter 138,77 punto, varsayılan sütun
    /// %150 ekranda 49,21; Arial 10'da 11 karakter 60,75; satırlar 14,52.
    #[test]
    fn cells_are_as_large_as_excel_prints_them() {
        let env = Env::new(crate::xlsx::kit::fonts(), Locale::En, Cells::Excel);
        let grid = |name: &str, size: f64| {
            let base = FontStyle {
                name: name.into(),
                size,
                ..Default::default()
            };
            Grid::new(&env, base, Cells::Excel)
        };
        let sheet = |row: Option<f64>, widths: &[f64]| Sheet {
            default_height: row,
            cols: widths
                .iter()
                .map(|w| crate::xlsx::Col {
                    first: 0,
                    last: 0,
                    width: Some(*w),
                    hidden: false,
                    style: 0,
                })
                .collect(),
            ..Default::default()
        };
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.07, "{a} {b}");
        let calibri = grid("Calibri", 11.0);
        near(calibri.digit, 5.64);
        near(calibri.pad.0, 2.4);
        near(calibri.pad.1, 1.44);
        // %200 ekranda kaydedilmiş: 369 ve 285 piksel.
        let s = calibri.screen(&env, &sheet(Some(14.25), &[24.597_656_25, 19.0]));
        assert_eq!(s.dpi, 192.0);
        near(calibri.column(24.597_656_25, s), 138.77);
        near(calibri.column(19.0, s), 107.16);
        near(calibri.row(57.0, s), 58.08);
        // Aynı satır yüksekliği, 96 dpi'ın genişlikleriyle.
        let s = calibri.screen(&env, &sheet(Some(14.25), &[20.570_312_5, 9.140_625]));
        assert_eq!(s.dpi, 96.0);
        near(calibri.row(28.5, s), 27.6);
        // Varsayılan satır her ekranda aynı basılır; varsayılan sütun basılmaz.
        for (row, column) in [(15.0, 51.57), (14.4, 50.13), (14.5, 49.21), (14.25, 51.14)] {
            let s = calibri.screen(&env, &sheet(Some(row), &[]));
            near(calibri.row(row, s), 14.52);
            near(calibri.row(row * 4.0, s), 58.08);
            near(calibri.default_column(8.0, s), column);
        }
        // 14 puntoluk varsayılan satır %300 ekrana da uyar ama başka bir yazı tipinindir: gerçek Excel
        // PDF'inde (sözleşme listesi) sütunlar %100 ekrandadır.
        let s = calibri.screen(&env, &sheet(Some(14.0), &[]));
        assert!(s.dpi <= 192.0, "{}", s.dpi);
        let arial = grid("Arial", 10.0);
        let s = arial.screen(&env, &sheet(Some(15.0), &[28.140_625, 11.0]));
        near(arial.column(11.0, s), 60.75);
        near(arial.column(28.140_625, s), 155.42);
        near(arial.row(15.0, s), 14.52);
        near(arial.row(23.25, s), 22.56);
        // Ölçekli kâğıtta da tam nokta: 16,5 puntoluk satır %73'te 97 nokta.
        near(arial.scaled(arial.row(16.5, s), 0.73), 11.64);
        near(arial.scaled(arial.row(15.0, s), 0.74), 10.8);
        // Küçük yazı tipinde satır daha çok sıkışır: 11,25 punto 85 nokta.
        let small = grid("Arial", 8.0);
        let s = small.screen(&env, &sheet(Some(11.25), &[49.164_062_5, 5.0]));
        near(small.row(11.25, s), 10.2);
        near(small.column(5.0, s), 22.2);
        near(calibri.font(11.0), 11.04);
        // Çizginin payı ölçekle küçülmez; bölünen yazıda iki yanın toplamı 2 × 12 + 6 noktadır.
        assert_eq!(calibri.sides(false, 1.0), calibri.pad);
        near(calibri.sides(false, 0.5).0, 0.96 + 0.72);
        near(calibri.sides(true, 0.5).1, 0.48);
        near(calibri.sides(true, 1.0).1, 1.2);
        // Yazı satır kutusunun sekiz nokta altında başlar; yarı ölçekte bu pay küçülmez.
        assert_eq!((calibri.gap(1.0).0, calibri.gap(0.5).0), (LINE, LINE));
        near(calibri.gap(1.0).1, 0.24);
        near(calibri.gap(0.5).1, -0.36);
        near(calibri.sink(1.0), 0.48);
        near(calibri.sink(0.5), 0.72);
        // Kâğıda göre duran üst bilgi kenar boşluğunu izlemez.
        assert_eq!(calibri.banner(false, 20.0, 30.0), (20.0, 30.0));
        assert_eq!(calibri.banner(true, 20.0, 30.0), (54.96, 54.96));
    }

    #[test]
    fn libreoffice_sizes_stay_available_for_comparison() {
        let env = Env::new(crate::xlsx::kit::fonts(), Locale::En, Cells::Excel);
        let base = FontStyle {
            name: "Calibri".into(),
            size: 11.0,
            ..Default::default()
        };
        let g = Grid::new(&env, base, Cells::LibreOffice);
        let s = g.screen(&env, &Sheet::default());
        assert_eq!((g.digit, g.default_column(8.0, s)), (5.55, 48.15));
        assert_eq!(
            (g.row(14.5, s), g.scaled(10.0, 0.5), g.pad),
            (14.25, 5.0, (1.0, 1.0))
        );
    }

    /// Excel'in kaydettiği sütun genişliklerinden (1.300 sayfa) rakamın ekrandaki pikseli.
    #[test]
    fn digits_have_the_pixels_of_the_screen() {
        let env = Env::new(crate::xlsx::kit::fonts(), Locale::En, Cells::Excel);
        let mut wrong = vec![];
        for (name, size, dpi, want) in [
            ("Calibri", 11.0, 96.0, 7.0),
            ("Calibri", 11.0, 120.0, 9.0),
            ("Calibri", 11.0, 144.0, 11.0),
            ("Calibri", 12.0, 96.0, 8.0),
            ("Calibri", 12.0, 144.0, 12.0),
            ("Arial", 8.0, 96.0, 6.0),
            ("Arial", 8.0, 120.0, 7.0),
            ("Arial", 8.0, 144.0, 9.0),
            ("Arial", 10.0, 96.0, 7.0),
            ("Arial", 10.0, 120.0, 9.0),
            ("Arial", 10.0, 144.0, 11.0),
            ("Arial", 11.0, 96.0, 8.0),
            ("Arial", 11.0, 120.0, 10.0),
            ("Arial", 12.0, 96.0, 9.0),
            ("Times New Roman", 10.0, 96.0, 6.0),
            ("Times New Roman", 12.0, 96.0, 8.0),
            ("ＭＳ Ｐゴシック", 11.0, 96.0, 8.0),
            ("ＭＳ Ｐゴシック", 11.0, 120.0, 9.0),
            ("ＭＳ Ｐゴシック", 11.0, 144.0, 11.0),
            ("Aptos Narrow", 11.0, 96.0, 7.0),
            ("Aptos Narrow", 11.0, 144.0, 11.0),
            ("Courier", 10.0, 96.0, 8.0),
            ("Courier", 10.0, 144.0, 12.0),
            ("Tahoma", 10.0, 192.0, 15.0),
            ("游ゴシック", 11.0, 96.0, 8.0),
            ("游ゴシック", 11.0, 120.0, 10.0),
            ("游ゴシック", 11.0, 144.0, 12.0),
        ] {
            let base = FontStyle {
                name: name.into(),
                size,
                ..Default::default()
            };
            let got = Grid::new(&env, base, Cells::Excel).pixels(dpi);
            if got != want {
                wrong.push((name, size, dpi, want, got));
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// Satırı Latin yazı tiplerininkinden ayrılanlar: ekrandaki yükseklikler dosyalardan, kâğıttakiler
    /// gerçek Excel PDF'lerinden (MS PGothic beş, Aptos Narrow yedi belgede).
    #[test]
    fn rows_of_the_japanese_and_the_new_default_font() {
        let env = Env::new(crate::xlsx::kit::fonts(), Locale::En, Cells::Excel);
        let font = |name: &str, size| FontStyle {
            name: name.into(),
            size,
            ..Default::default()
        };
        for (size, dpi, want) in [
            (9.0, 96.0, 11.25),
            (10.0, 96.0, 12.0),
            (11.0, 96.0, 13.5),
            (12.0, 96.0, 14.25),
            (14.0, 96.0, 17.25),
            (16.0, 96.0, 18.75),
            (11.0, 120.0, 13.2),
            (11.0, 144.0, 13.0),
        ] {
            let got = env.line_at(&font("ＭＳ Ｐゴシック", size), dpi);
            assert!((got - want).abs() < 0.01, "{size} {dpi}: {got}");
        }
        for (name, size, default, row, scale, want) in [
            ("ＭＳ Ｐゴシック", 11.0, 13.5, 44.25, 1.0, 40.08),
            ("ＭＳ Ｐゴシック", 14.0, 17.25, 13.5, 0.91, 10.8),
            ("Aptos Narrow", 11.0, 15.0, 15.0, 1.0, 15.24),
        ] {
            let g = Grid::new(&env, font(name, size), Cells::Excel);
            let sheet = Sheet {
                default_height: Some(default),
                ..Default::default()
            };
            let got = g.scaled(g.row(row, g.screen(&env, &sheet)), scale);
            assert!((got - want).abs() < 0.07, "{name} {size}: {got}");
        }
    }
}
