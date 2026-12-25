//! Bir belgenin bütün çizimlerinin birlikte harcayabildiği. Sınır çizim başına olsaydı birkaç
//! kilobaytlık dosya, sınırın altındaki ağır bir çizimi yüzlerce kez çağırıp belleği doldururdu.

use std::cell::{Cell, RefCell};

use image::RgbaImage;

use crate::warning::{Warning, Warnings};

/// Bir EMF ya da WMF'den yazılan SVG'nin üst sınırı, bayt.
const ONE: usize = 64 << 20;
/// Hepsinin toplamı.
const DRAWN: usize = 256 << 20;
/// Onların yazılarındaki harfler; dizilen her harf ~1 KB tutar.
const LETTERS: usize = 300_000;
/// Ayrı bir yazı parçasının harf karşılığı.
const PIECE: usize = 20;
/// Bükülmüş yazıların (WordArt) çizgi parçaları; her biri dizgide ~3 KB tutar.
const BENT: usize = 300_000;
/// Saydamlık, parlaklık gibi etkiler uygulanan resimlerin noktaları; milyonu ~20 ms sürer.
const EFFECTS: u64 = 1_500_000_000;
/// Son bu kadarında etkili resimler `SMALL`dan büyük tutulmaz.
const LAST: u64 = 300_000_000;
const SMALL: u64 = 1_500_000;
/// Sunumun ve SmartArt'ın şekilleri için yazılan kodun toplamı: ~150.000 yazılı şekil.
const CODE: usize = 128 << 20;
/// Kodu ilkinden uzun sunum (~20.000 yazılı şekil) ikincisi kadar parçalarla dizilir. Öyle sunumun
/// PDF'inde yer imi ve erişilebilirlik etiketi olmaz.
const PARTS: [usize; 2] = [16 << 20, 4 << 20];

pub(crate) struct Budget {
    one: usize,
    drawn: Cell<usize>,
    letters: Cell<usize>,
    bent: Cell<usize>,
    effects: Cell<u64>,
    /// Etkisiz kalan resim oldu.
    dull: Cell<bool>,
    /// Etki için açılmış son resim: aynı resim ardı ardına değişik etkilerle kullanılabilir.
    pub opened: RefCell<Option<(String, RgbaImage)>>,
    code: Cell<usize>,
    pub parts: [usize; 2],
    /// Sınır yüzünden bir çizim eksik kaldı.
    cut: Cell<bool>,
}

impl Default for Budget {
    fn default() -> Self {
        Budget {
            one: ONE,
            drawn: Cell::new(DRAWN),
            letters: Cell::new(LETTERS),
            bent: Cell::new(BENT),
            effects: Cell::new(EFFECTS),
            dull: Cell::new(false),
            opened: RefCell::new(None),
            code: Cell::new(CODE),
            parts: PARTS,
            cut: Cell::new(false),
        }
    }
}

/// `n`i düşer; yetmiyorsa kalan da biter.
fn take(from: &Cell<usize>, n: usize) -> bool {
    let left = from.get().checked_sub(n);
    from.set(left.unwrap_or(0));
    left.is_some()
}

impl Budget {
    /// Çizim başına `one`, toplam `drawn` bayt.
    #[cfg(test)]
    pub fn small(one: usize, drawn: usize) -> Self {
        Budget {
            one,
            drawn: Cell::new(drawn),
            ..Budget::default()
        }
    }

    /// Resim etkilerine `effects` nokta.
    #[cfg(test)]
    pub fn dull(effects: u64) -> Self {
        Budget {
            effects: Cell::new(effects),
            ..Budget::default()
        }
    }

    /// Şekillere `code` bayt.
    #[cfg(test)]
    pub fn terse(code: usize) -> Self {
        Budget {
            code: Cell::new(code),
            ..Budget::default()
        }
    }

    /// Bükülen yazılara `bent` çizgi parçası.
    #[cfg(test)]
    pub fn stiff(bent: usize) -> Self {
        Budget {
            bent: Cell::new(bent),
            ..Budget::default()
        }
    }

    /// Çizimin SVG'si sınıra ulaştı mı; ulaştıysa gerisi çizilmez, bildirilir.
    pub fn full(&self, bytes: usize) -> bool {
        bytes >= self.one && !self.cut()
    }

    /// Çizim dosyasının `bytes` baytlık SVG'si alınabilir mi.
    pub fn drawing(&self, bytes: usize) -> bool {
        take(&self.drawn, bytes)
    }

    /// Çizimdeki `letters` harflik yazı parçası alınabilir mi.
    pub fn text(&self, letters: usize) -> bool {
        take(&self.letters, letters + PIECE) || self.cut()
    }

    /// Bükülen yazının `steps` çizgi parçası alınabilir mi.
    pub fn bend(&self, steps: usize) -> bool {
        self.bends() && take(&self.bent, steps)
    }

    /// Yazı bükmeye yer kaldı mı.
    pub fn bends(&self) -> bool {
        self.bent.get() > 0
    }

    /// `size` noktalık resme etki uygulanabilir mi; uygulanırsa resmin en çok kaç nokta kalacağı.
    pub fn effect(&self, size: u64) -> Option<u64> {
        let left = self.effects.get();
        let most = if left > LAST { size } else { size.min(SMALL) };
        self.effects.set(left.saturating_sub(most));
        self.dull.set(self.dull.get() || left < most);
        (left >= most).then_some(most)
    }

    /// Yazılmakta olan şeklin kodu sığıyor mu.
    pub fn fits(&self, code: usize) -> bool {
        code <= self.code.get()
    }

    /// Yazılan şeklin kodunu düşer.
    pub fn wrote(&self, code: usize) -> bool {
        take(&self.code, code)
    }

    /// Bir çizimin eksik kaldığını not eder; hep `false`.
    pub fn cut(&self) -> bool {
        self.cut.set(true);
        false
    }

    pub fn report(&self, warn: &mut Warnings) {
        if self.cut.get() {
            warn.add(Warning::UnsupportedImage);
        }
        if self.dull.get() {
            warn.add(Warning::Shape);
        }
    }
}
