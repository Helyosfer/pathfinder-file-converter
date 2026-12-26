//! Typst'in dizgi motoru. Kaynak bizim ürettiğimiz koddur; belgeden gelen yazı her zaman dizge
//! değişmezi olarak girer ([`lit`]), kod olarak yorumlanamaz.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Duration, NativeElement, Selector, Smart, Value};
use typst::introspection::{Introspector, MetadataElem, Tag};
use typst::layout::{Abs, Em, Frame, FrameItem, GroupItem, PlaceElem, Point, Transform};
use typst::model::Document;
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook, Glyph, TextItem};
use typst::utils::LazyHash;
use typst::visualize::{Color, ExchangeFormat, Paint, RasterImage};
use typst::{Library, LibraryExt, World};
use typst_layout::Page;
pub(crate) use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;

use crate::computer::Computer;
use crate::OfficeError;

/// Kullanılabilir yazı tipleri.
pub struct Fonts {
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    /// Ölçülmüş harf genişlikleri (em); yazı tipi sırası ve harf.
    advances: Mutex<HashMap<(usize, char), Option<f64>>>,
    /// Bulunmayan yazı tipi (küçük harfle) → genişlikleri ona uydurulmuş benzeri.
    alike: HashMap<String, String>,
    /// Hiçbirinde olmayan harfler için bakılacak yer.
    computer: Option<Arc<Computer>>,
    /// Oradan alınan aileler, alınma sırasıyla.
    borrowed: Vec<String>,
}

/// Belgenin kendi taşıdığı yazı tipinin aile adının sonu.
pub(crate) const OWN: &str = " pfe";

/// Satır yüksekliği için em cinsinden ölçüler.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LineMetrics {
    pub ascent: f64,
    pub descent: f64,
}

impl Fonts {
    /// Programla gelen yazı tipleri (`fonts/`).
    pub fn bundled() -> Self {
        macro_rules! fonts {
            ($($n:literal),+ $(,)?) => {
                [$(&include_bytes!(concat!("../fonts/", $n, ".ttf"))[..]),+]
            };
        }
        let files = fonts!(
            "Caladea-Bold",
            "Caladea-BoldItalic",
            "Caladea-Italic",
            "Caladea-Regular",
            "Carlito-Bold",
            "Carlito-BoldItalic",
            "Carlito-Italic",
            "Carlito-Regular",
            "DejaVuSans-Bold",
            "DejaVuSans-BoldOblique",
            "DejaVuSans-Oblique",
            "DejaVuSans",
            "LiberationMono-Bold",
            "LiberationMono-BoldItalic",
            "LiberationMono-Italic",
            "LiberationMono-Regular",
            "LiberationSans-Bold",
            "LiberationSans-BoldItalic",
            "LiberationSans-Italic",
            "LiberationSans-Regular",
            "PathfinderNarrowSans-Bold",
            "PathfinderNarrowSans-BoldItalic",
            "PathfinderNarrowSans-Italic",
            "PathfinderNarrowSans-Regular",
            "LiberationSerif-Bold",
            "LiberationSerif-BoldItalic",
            "LiberationSerif-Italic",
            "LiberationSerif-Regular",
            "STIXTwoMath-Regular",
        );
        let fonts: Vec<Font> = files
            .into_iter()
            .flat_map(|data| Font::iter(Bytes::new(data)).collect::<Vec<_>>())
            .collect();
        Self::from_fonts(fonts)
    }

    pub fn from_data(files: impl IntoIterator<Item = Vec<u8>>) -> Self {
        let fonts: Vec<Font> = files
            .into_iter()
            .flat_map(|data| Font::iter(Bytes::new(data)).collect::<Vec<_>>())
            .collect();
        Self::from_fonts(fonts)
    }

    fn from_fonts(mut fonts: Vec<Font>) -> Self {
        // Formüller Cambria Math'in ölçüleriyle dizilir.
        for f in &mut fonts {
            if f.info().family == crate::faces::MATH_FONT {
                let mut data = f.data().to_vec();
                if crate::faces::fit_math(&mut data).is_some() {
                    if let Some(fitted) = Font::new(Bytes::new(data), f.index()) {
                        *f = fitted;
                    }
                }
            }
        }
        Fonts {
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
            advances: Mutex::default(),
            alike: HashMap::new(),
            computer: None,
            borrowed: vec![],
        }
    }

    /// Hiçbirinde olmayan harfler için bu bilgisayarın yazı tiplerine de bakılır.
    pub fn with_computer(self) -> Self {
        self.beside(Arc::default())
    }

    pub(crate) fn beside(mut self, computer: Arc<Computer>) -> Self {
        self.computer = Some(computer);
        self
    }

    /// `texts`te geçip hiçbirinde olmayan harflerin yazı tipleriyle birlikte; eksik harf yoksa ya da
    /// bulunamadıysa `None`. `named`: belgede adı geçen yazı tipleri, bilgisayarda varsa onlar seçilir.
    pub(crate) fn completed<'t>(
        &self,
        texts: impl Iterator<Item = Cow<'t, str>>,
        named: impl Iterator<Item = &'t str>,
    ) -> Option<Self> {
        let computer = self.computer.as_ref()?;
        let mut letters = BTreeSet::new();
        for t in texts {
            letters.extend(t.chars().filter(|c| *c > '\u{24f}' && drawable(*c)));
        }
        let missing: BTreeSet<char> = letters.into_iter().filter(|c| !self.covers(*c)).collect();
        if missing.is_empty() {
            return None;
        }
        let taken = computer.draw(&missing, &named.collect());
        if taken.fonts.is_empty() {
            return None;
        }
        let mut borrowed = self.borrowed.clone();
        borrowed.extend(taken.fonts.iter().map(|f| f.info().family.clone()));
        borrowed.dedup();
        let fonts = self.fonts.iter().cloned().chain(taken.fonts).collect();
        let mut out = Self::from_fonts(fonts).beside(computer.clone());
        out.alike.clone_from(&self.alike);
        let names = taken.names.into_iter();
        out.alike
            .extend(names.map(|(n, family)| (n.trim().to_lowercase(), family)));
        out.borrowed = borrowed;
        Some(out)
    }

    /// Bilgisayardan alınan aileler, denenecekleri sırayla: önce belgenin `wanted` dediği.
    pub(crate) fn borrowed<'f>(&'f self, wanted: Option<&str>) -> impl Iterator<Item = &'f str> {
        let own = wanted.and_then(|w| {
            let name = self.alike(w).map_or(w, String::as_str);
            self.borrowed.iter().find(|b| b.eq_ignore_ascii_case(name))
        });
        let rest = self.borrowed.iter().filter(move |b| Some(*b) != own);
        own.into_iter().chain(rest).map(String::as_str)
    }

    /// Belgenin kendi taşıdığı yazı tipleriyle birlikte. Motorun gördüğü aile adı [`OWN`] ile biter.
    /// `letters`: onlarla yazılabilecek harfler. Bu harflerle PDF'e konamayan bozuk yazı tipi alınmaz;
    /// ikinci değer, alınmayan oldu mu.
    pub(crate) fn with_own(&self, list: Vec<(String, Vec<u8>)>, letters: &str) -> (Self, bool) {
        let mut fonts = self.fonts.clone();
        let mut alike = self.alike.clone();
        let mut broken = false;
        for (name, data) in list {
            match Font::new(Bytes::new(data), 0).filter(|f| carries(f, letters)) {
                Some(f) => {
                    alike.insert(name.trim().to_lowercase(), format!("{name}{OWN}"));
                    fonts.push(f);
                }
                None => broken = true,
            }
        }
        let mut out = Self::from_fonts(fonts);
        out.alike = alike;
        out.computer.clone_from(&self.computer);
        (out, broken)
    }

    /// Belgede adı geçip bulunmayan yazı tiplerinin benzerleriyle birlikte (`lookalike.rs`).
    pub(crate) fn with_lookalikes<'n>(&self, names: impl Iterator<Item = &'n str>) -> Self {
        let missing: Vec<&str> = names
            .filter(|n| !self.has(n) && self.alike(n).is_none())
            .collect();
        let mut fonts = self.fonts.clone();
        fonts.extend(crate::lookalike::make(missing.iter().copied(), &self.fonts));
        let mut out = Self::from_fonts(fonts);
        out.alike.clone_from(&self.alike);
        out.computer.clone_from(&self.computer);
        for n in missing {
            if let Some(f) = crate::lookalike::family(n).filter(|f| out.has(f)) {
                out.alike.insert(n.trim().to_lowercase(), f);
            }
        }
        out
    }

    /// Hiç tanımadığımız yazı tipinin yerine konacak gömülü yazı tipi.
    pub(crate) fn stand_in(&mut self, name: &str, family: &str) {
        if !self.has(name) {
            let key = name.trim().to_lowercase();
            self.alike.entry(key).or_insert_with(|| family.to_owned());
        }
    }

    fn alike(&self, name: &str) -> Option<&String> {
        self.alike.get(&name.trim().to_lowercase())
    }

    /// Klasördeki `.ttf`/`.otf` dosyaları.
    pub fn from_dir(dir: &Path) -> std::io::Result<Self> {
        let mut paths: Vec<_> = std::fs::read_dir(dir)?
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| {
                p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf"))
            })
            .collect();
        paths.sort();
        let files = paths
            .iter()
            .map(std::fs::read)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::from_data(files))
    }

    #[cfg(test)]
    pub(crate) fn list(&self) -> &[Font] {
        &self.fonts
    }

    #[cfg(test)]
    pub(crate) fn computer(&self) -> Option<&Computer> {
        self.computer.as_deref()
    }

    pub(crate) fn has(&self, family: &str) -> bool {
        self.book.contains_family(&family.to_lowercase())
    }

    /// Harf, yazı tiplerinden birinde var mı.
    pub(crate) fn covers(&self, c: char) -> bool {
        self.fonts
            .iter()
            .any(|f| f.info().coverage.contains(c as u32))
    }

    /// Office harf çiftlerini yalnız eski `kern` tablosundan sıkıştırır; belgenin taşıdığı yazı
    /// tiplerinin çoğunda o tablo yoktur.
    pub(crate) fn kerned(&self, family: &str) -> bool {
        !family.ends_with(OWN)
            || self.face(family, false).is_some_and(|i| {
                crate::glyph::table(self.fonts[i].data().as_slice(), b"kern").is_some()
            })
    }

    /// Ailenin kalını var mı.
    pub(crate) fn has_bold(&self, family: &str) -> bool {
        self.face(family, true).is_some_and(|i| {
            self.fonts[i].info().variant.weight >= typst::text::FontWeight::SEMIBOLD
        })
    }

    fn face(&self, family: &str, bold: bool) -> Option<usize> {
        let want = if bold { 700 } else { 400 };
        (0..self.fonts.len())
            .filter(|i| {
                let info = self.fonts[*i].info();
                info.family.eq_ignore_ascii_case(family)
                    && info.variant.style == typst::text::FontStyle::Normal
            })
            .min_by_key(|i| {
                self.fonts[*i]
                    .info()
                    .variant
                    .weight
                    .to_number()
                    .abs_diff(want)
            })
    }

    /// Yazının genişliği, em. Harf aralığı düzeltmesi (kerning) sayılmaz.
    pub(crate) fn width(&self, family: &str, bold: bool, text: &str) -> f64 {
        self.width_by(family, bold, text, |w| w)
    }

    /// `width`, her harfin genişliği `each`den geçirilerek.
    pub(crate) fn width_by(
        &self,
        family: &str,
        bold: bool,
        text: &str,
        each: impl Fn(f64) -> f64,
    ) -> f64 {
        let faces = [self.face(family, bold), self.face("DejaVu Sans", bold)];
        let mut known = self.advances.lock().unwrap_or_else(|e| e.into_inner());
        text.chars()
            .map(|c| {
                faces
                    .into_iter()
                    .flatten()
                    .find_map(|i| *known.entry((i, c)).or_insert_with(|| self.advance(i, c)))
                    .unwrap_or(if c as u32 > 0x2E80 { 1.0 } else { 0.5 })
            })
            .map(each)
            .sum()
    }

    fn advance(&self, i: usize, c: char) -> Option<f64> {
        let font = self.fonts[i].clone();
        let variant = font.info().variant;
        let font = font.instantiate(variant, typst::layout::Abs::pt(11.0), &Default::default());
        let ttf = font.ttf();
        let g = ttf.glyph_index(c)?;
        Some(f64::from(ttf.glyph_hor_advance(g)?) / f64::from(ttf.units_per_em()))
    }

    /// Alt çizginin taban çizgisinden uzaklığı ve kalınlığı, em.
    pub(crate) fn underline(&self, family: &str, bold: bool) -> (f64, f64) {
        self.face(family, bold).map_or((0.1, 0.05), |i| {
            let font = &self.fonts[i];
            let m = font
                .clone()
                .instantiate(
                    font.info().variant,
                    typst::layout::Abs::pt(11.0),
                    &Default::default(),
                )
                .metrics()
                .underline;
            (-m.position.get(), m.thickness.get())
        })
    }

    /// Harfin çizgilerini `pen`e yazar; genişliği ve em'i yazı tipinin birimiyle döner.
    pub(crate) fn outline(
        &self,
        family: &str,
        bold: bool,
        italic: bool,
        c: char,
        pen: &mut dyn ttf_parser::OutlineBuilder,
    ) -> Option<(f64, f64)> {
        [family, "Liberation Sans", "DejaVu Sans"]
            .iter()
            .find_map(|name| {
                let font = self
                    .fonts
                    .iter()
                    .filter(|f| f.info().family.eq_ignore_ascii_case(name))
                    .filter(|f| f.info().coverage.contains(c as u32))
                    .min_by_key(|f| {
                        let v = f.info().variant;
                        let heavy = v.weight >= typst::text::FontWeight::SEMIBOLD;
                        let slanted = v.style != typst::text::FontStyle::Normal;
                        let narrow = v.stretch < typst::text::FontStretch::NORMAL;
                        (narrow, heavy != bold, slanted != italic)
                    })?;
                let size = typst::layout::Abs::pt(11.0);
                let font = font
                    .clone()
                    .instantiate(font.info().variant, size, &Default::default());
                let ttf = font.ttf();
                let g = ttf.glyph_index(c)?;
                let wide = f64::from(ttf.glyph_hor_advance(g)?);
                ttf.outline_glyph(g, pen);
                Some((wide, f64::from(ttf.units_per_em())))
            })
    }

    /// Satır yüksekliğinin taban çizgisi üstünde kalan payı (PowerPoint); satır aralığı payı sayılmaz.
    /// Ölçü, `USE_TYPO_METRICS` açıksa typo (Aptos), değilse win ölçüsüdür.
    pub(crate) fn ascent_share(&self, family: &str) -> Option<f64> {
        let font = self.fonts.iter().find(|f| {
            let i = f.info();
            i.family.eq_ignore_ascii_case(family)
                && i.variant.style == typst::text::FontStyle::Normal
        })?;
        let size = typst::layout::Abs::pt(11.0);
        let font = font
            .clone()
            .instantiate(font.info().variant, size, &Default::default());
        let ttf = font.ttf();
        let (asc, desc) = match ttf.tables().os2 {
            Some(o) if o.use_typographic_metrics() => (
                f64::from(o.typographic_ascender()),
                -f64::from(o.typographic_descender()),
            ),
            Some(o) => (
                f64::from(o.windows_ascender()),
                -f64::from(o.windows_descender()),
            ),
            None => (f64::from(ttf.ascender()), -f64::from(ttf.descender())),
        };
        (asc > 0.0 && desc >= 0.0).then(|| asc / (asc + desc))
    }

    /// LibreOffice'in satır ölçüleri, em: üst, alt ve satır arası boşluk. `USE_TYPO_METRICS` açıksa
    /// typo, değilse hhea.
    pub(crate) fn hhea(&self, family: &str, bold: bool) -> (f64, f64, f64) {
        let Some(i) = self.face(family, bold) else {
            return (0.95, 0.27, 0.0);
        };
        let font = self.fonts[i].clone();
        let variant = font.info().variant;
        let font = font.instantiate(variant, typst::layout::Abs::pt(11.0), &Default::default());
        let ttf = font.ttf();
        let em = f64::from(ttf.units_per_em()).max(1.0);
        let v = match ttf.tables().os2.filter(|o| o.use_typographic_metrics()) {
            Some(o) => (
                o.typographic_ascender(),
                o.typographic_descender(),
                o.typographic_line_gap(),
            ),
            None => (ttf.ascender(), ttf.descender(), ttf.line_gap()),
        };
        (
            f64::from(v.0) / em,
            -f64::from(v.1) / em,
            f64::from(v.2).max(0.0) / em,
        )
    }

    /// LibreOffice'in `size` puntodaki satırı: ölçüler 8640 noktalık bir inçte tam sayıya, sonra
    /// twip'e yuvarlanır. `symbols`: işaretler onun OpenSymbol tipiyle ölçülür. `leading`: yazı
    /// tipinin satır arası boşluğu da sayılır.
    pub(crate) fn twip_metrics(
        &self,
        family: &str,
        symbols: bool,
        leading: bool,
        size: f64,
    ) -> LineMetrics {
        let (a, d, g) = if symbols {
            (0.6934, 0.2158, 0.1499)
        } else {
            self.hhea(family, false)
        };
        let dots = |v: f64| (v * size * 120.0).round();
        let gap = if leading {
            (dots(g) / 6.0).round()
        } else {
            0.0
        };
        let ascent = (dots(a) / 6.0).round() + gap;
        let height = ((dots(a) + dots(d)) / 6.0).round() + gap;
        let em = (size * 20.0).max(0.02);
        LineMetrics {
            ascent: ascent / em,
            descent: (height - ascent) / em,
        }
    }

    /// Word'ün satır yüksekliği: `USE_TYPO_METRICS` açıksa typo, değilse win ölçüleri.
    pub(crate) fn line_metrics(&self, family: &str) -> LineMetrics {
        let fallback = LineMetrics {
            ascent: 0.95,
            descent: 0.27,
        };
        let Some(font) = self.fonts.iter().find(|f| {
            let i = f.info();
            i.family.eq_ignore_ascii_case(family)
                && i.variant.style == typst::text::FontStyle::Normal
                && i.variant.weight == typst::text::FontWeight::REGULAR
        }) else {
            return fallback;
        };
        let size = typst::layout::Abs::pt(11.0);
        let font = font
            .clone()
            .instantiate(font.info().variant, size, &Default::default());
        let ttf = font.ttf();
        let upem = f64::from(ttf.units_per_em());
        let (h_asc, h_desc) = (f64::from(ttf.ascender()), -f64::from(ttf.descender()));
        let h_gap = f64::from(ttf.line_gap()).max(0.0);
        let (asc, desc) = match ttf.tables().os2 {
            Some(os2) if !os2.use_typographic_metrics() => {
                let asc = f64::from(os2.windows_ascender());
                let desc = -f64::from(os2.windows_descender());
                // GDI'nin "external leading"i: hhea aralığının win ölçülerine sığmayan kısmı.
                (asc + (h_gap - (asc + desc - h_asc - h_desc)).max(0.0), desc)
            }
            _ => (h_asc + h_gap, h_desc),
        };
        if asc <= 0.0 || upem <= 0.0 {
            return fallback;
        }
        LineMetrics {
            ascent: asc / upem,
            descent: (desc / upem).max(0.0),
        }
    }
}

impl Fonts {
    /// Yazı tipinin satır arası boşluğundan win ölçülerine sığmayan kısım, em (GDI "external
    /// leading"); `line_metrics` bunu yukarıya katar.
    pub(crate) fn leading(&self, family: &str) -> f64 {
        let Some(font) = self.face(family, false).map(|i| self.fonts[i].clone()) else {
            return 0.0;
        };
        let variant = font.info().variant;
        let font = font.instantiate(variant, Abs::pt(11.0), &Default::default());
        let ttf = font.ttf();
        match ttf.tables().os2 {
            Some(os2) if !os2.use_typographic_metrics() => {
                let win = f64::from(os2.windows_ascender()) - f64::from(os2.windows_descender());
                let own = f64::from(ttf.ascender()) - f64::from(ttf.descender());
                let gap = f64::from(ttf.line_gap()).max(0.0);
                (gap - (win - own)).max(0.0) / f64::from(ttf.units_per_em()).max(1.0)
            }
            _ => 0.0,
        }
    }
}

struct OfficeWorld<'a> {
    library: LazyHash<Library>,
    fonts: &'a Fonts,
    main: Source,
    files: &'a HashMap<String, Bytes>,
}

impl World for OfficeWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &self.fonts.book
    }
    fn main(&self) -> FileId {
        self.main.id()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() {
            Ok(self.main.clone())
        } else {
            Err(FileError::AccessDenied)
        }
    }
    /// Yalnızca belgeden çıkarıp belleğe koyduğumuz resimler.
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if *id.get().root() != VirtualRoot::Project {
            return Err(FileError::AccessDenied);
        }
        self.files
            .get(id.get().vpath().get_without_slash())
            .cloned()
            .ok_or(FileError::AccessDenied)
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.fonts.get(index).cloned()
    }
    fn today(&self, _: Option<Duration>) -> Option<Datetime> {
        None
    }
}

/// Belgeden çıkarılan resimler; ad motorun gördüğü yoldur.
pub(crate) type Images = HashMap<String, Bytes>;

/// Bir seferde dizilen en uzun kod. Motor kodun 60–90 katı bellek tutar; büyük belgelerin en büyüğü
/// (857 sayfalık OpenDocument tanımı) 9 MB'tır.
const MAX_SOURCE: usize = 40 << 20;

/// Kodun kullandığı resimler.
pub(crate) fn used<'c>(images: &Images, code: impl IntoIterator<Item = &'c str>) -> Images {
    let names = code.into_iter().flat_map(|c| c.split("image(\"").skip(1));
    let names = names.filter_map(|t| images.get_key_value(t.split('"').next()?));
    names.map(|(n, d)| (n.clone(), d.clone())).collect()
}

pub(crate) fn layout(
    source: String,
    fonts: &Fonts,
    images: &Images,
) -> Result<PagedDocument, OfficeError> {
    if source.len() > MAX_SOURCE {
        return Err(OfficeError::TooLarge);
    }
    typst_layout::ADVANCES.get_or_init(|| crate::faces::by_tag);
    typst_layout::KERNING.get_or_init(|| crate::faces::kerning);
    typst_layout::MATH_LETTERS.get_or_init(|| crate::faces::math_letter);
    let text = std::iter::once(Cow::Borrowed(source.as_str()));
    let more = fonts.completed(text, std::iter::empty());
    let fonts = more.as_ref().unwrap_or(fonts);
    decode_once(&used(images, [source.as_str()]));
    let path = VirtualPath::new("main.typ").map_err(|_| OfficeError::Encode)?;
    let id = FileId::new(RootedPath::new(VirtualRoot::Project, path));
    let world = OfficeWorld {
        library: LazyHash::new(Library::default()),
        fonts,
        main: Source::new(id, source),
        files: images,
    };
    typst::compile::<PagedDocument>(&world)
        .output
        .map_err(|errors| {
            // Yalnızca geliştirirken: kaynak parçası belge içeriği taşıyabilir.
            if cfg!(debug_assertions) && std::env::var_os("PF_OFFICE_DEBUG").is_some() {
                for e in &errors {
                    let at = typst::WorldExt::range(&world, e.span);
                    let near = at
                        .and_then(|r| world.main.text().get(r))
                        .map(|t| t.chars().take(200).collect::<String>());
                    eprintln!("typst: {} {near:?}", e.message);
                }
            }
            OfficeError::Encode
        })
}

/// Büyük resimleri dizgiden önce birer kez çözer; motor sonucu saklar. Sayfalar aynı anda dizilir ve
/// her iş parçacığı ortak resmi yeniden çözerdi: 31 megapiksellik tek bir logo 1,8 GB tutuyordu.
fn decode_once(images: &Images) {
    let large: Vec<(&Bytes, ExchangeFormat)> = images
        .values()
        .filter_map(|data| {
            let read = image::ImageReader::new(Cursor::new(data.as_slice()));
            let (w, h) = read.with_guessed_format().ok()?.into_dimensions().ok()?;
            let big = u64::from(w) * u64::from(h) > 1_000_000;
            big.then_some((data, ExchangeFormat::detect(data)?))
        })
        .collect();
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|s| {
        for _ in 0..workers.min(large.len()) {
            s.spawn(|| {
                while let Some((data, format)) = large.get(next.fetch_add(1, Ordering::Relaxed)) {
                    // Açılamayan resmi motor kendisi bildirir.
                    let _ = RasterImage::plain((*data).clone(), *format);
                }
            });
        }
    });
}

/// Motor bu kodu dizip PDF'e yazabiliyor mu. Bozuk bir resim ya da yazı tipi bütün belgeyi düşürür;
/// bu yüzden önce tek başına denenir.
pub(crate) fn works(code: String, fonts: &Fonts, images: &Images) -> bool {
    let trial = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pdf_untagged(&layout(code, fonts, images)?)
    }));
    trial.is_ok_and(|t| t.is_ok())
}

/// Yazı tipi PDF'e konabiliyor mu: birkaç harfiyle denenir.
pub(crate) fn embeds(font: &Font) -> bool {
    let info = font.info();
    let letters: Vec<char> = info.coverage.iter().filter_map(char::from_u32).collect();
    let step = (letters.len() / 24).max(1);
    let some: String = letters.iter().skip(step / 2).step_by(step).collect();
    carries(font, &some)
}

/// Yazı tipi, `letters`ten kendisinde olanlarla PDF'e konabiliyor mu.
fn carries(font: &Font, letters: &str) -> bool {
    let info = font.info();
    let own = |c: &char| info.coverage.contains(*c as u32);
    let some: String = letters.chars().filter(own).collect();
    let code = format!("#text(font: {}, {})", lit(&info.family), lit(&some));
    works(code, &Fonts::from_fonts(vec![font.clone()]), &Images::new())
}

pub(crate) fn pdf(doc: &PagedDocument) -> Result<Vec<u8>, OfficeError> {
    with_tags(|tagged| export(doc, tagged))
}

/// Motor kimi belgenin etiketlerini kuramıyor (sayfaya sığmayan çok sayıda dipnot), kimisinde de
/// düşüyor (aynı hücre iki sayfada dizilmiş); etiketsiz PDF, hiç PDF olmamasından iyidir.
fn with_tags(write: impl Fn(bool) -> Result<Vec<u8>, OfficeError>) -> Result<Vec<u8>, OfficeError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| write(true))) {
        Ok(Ok(pdf)) => Ok(pdf),
        _ => write(false),
    }
}

/// Erişilebilirlik etiketleri olmadan. Büyük tabloda etiketler dosyanın onda dokuzudur; ayrı
/// dizilip birleştirilen sayfalarda da geçerli değildirler.
pub(crate) fn pdf_untagged(doc: &PagedDocument) -> Result<Vec<u8>, OfficeError> {
    export(doc, false)
}

fn export(doc: &PagedDocument, tagged: bool) -> Result<Vec<u8>, OfficeError> {
    // Belgenin yazarı, tarihi ve programı PDF'e geçmez.
    let opts = PdfOptions {
        creator: Smart::Custom(None),
        tagged,
        ..Default::default()
    };
    let guarded = guard_unknown(doc);
    typst_pdf::pdf(guarded.as_ref().unwrap_or(doc), &opts).map_err(|_| OfficeError::Encode)
}

/// Yazı tiplerimizde olmayan harf 0 numaralı glifle (boş kutu) çizilir. PDF okuyucuları bu glifin
/// yazı karşılığını yok sayar; karşılık ilk kullanan harfe yazıldığından o harf bütün belgede
/// kaybolur (`하천` → `천`). İlk kullanan görünmez bir boşluk olunca ötekilere yazıları ayrıca
/// işlenir. Böyle harf yoksa `None`.
fn guard_unknown(doc: &PagedDocument) -> Option<PagedDocument> {
    fn walk(from: &Frame, out: &mut Vec<TextItem>) {
        for (_, item) in from.items() {
            match item {
                FrameItem::Group(g) => walk(&g.frame, out),
                FrameItem::Text(t) => {
                    let Some(g) = t.glyphs.iter().find(|g| g.id == 0) else {
                        continue;
                    };
                    if out.iter().all(|o| o.font != t.font) {
                        out.push(TextItem {
                            size: Abs::pt(1.0),
                            fill: Paint::Solid(Color::from_u8(255, 255, 255, 0)),
                            stroke: None,
                            text: " ".into(),
                            glyphs: vec![Glyph {
                                x_advance: Em::zero(),
                                y_advance: Em::zero(),
                                range: 0..1,
                                ..g.clone()
                            }],
                            ..t.clone()
                        });
                    }
                }
                _ => {}
            }
        }
    }
    let mut first = vec![];
    for p in doc.pages() {
        walk(&p.frame, &mut first);
    }
    if first.is_empty() {
        return None;
    }
    let mut pages = doc.pages().to_vec();
    pages[0].frame.prepend_multiple(
        first
            .into_iter()
            .map(|t| (Point::zero(), FrameItem::Text(t))),
    );
    Some(PagedDocument::new(
        pages.into_iter().collect(),
        doc.info().clone(),
    ))
}

/// `#metadata(<sayı>)` işaretleri: değer, sayfa (0'dan) ve sayfadaki yükseklik.
pub(crate) fn marks(doc: &PagedDocument) -> Vec<(i64, usize, f64)> {
    let all = doc
        .introspector()
        .query(&Selector::Elem(MetadataElem::ELEM, None));
    all.iter()
        .filter_map(|m| {
            let Value::Int(v) = m.to_packed::<MetadataElem>()?.value else {
                return None;
            };
            let at = doc.introspector().position(m.location()?)?;
            Some((v, at.page.get() - 1, at.point.y.to_pt()))
        })
        .collect()
}

/// `pf-cut` işaretli bir kabın kestiği yerde yazı kalmış mı? Kaba yerleştirilen nesneler kesilmez.
pub(crate) fn cut_text(doc: &PagedDocument) -> bool {
    fn marked(f: &Frame) -> bool {
        f.items().any(|(_, item)| match item {
            FrameItem::Tag(Tag::Start(e, _)) => e
                .to_packed::<MetadataElem>()
                .is_some_and(|m| matches!(&m.value, Value::Str(s) if s.as_str() == "pf-cut")),
            _ => false,
        })
    }
    // `end`: kabın alt kenarı; bir kabın içinde değilse yok.
    fn walk(f: &Frame, y: f64, end: Option<f64>) -> bool {
        let mut object = None;
        f.items().any(|(pos, item)| {
            let y = y + pos.y.to_pt();
            let end = end.filter(|_| object.is_none());
            match item {
                FrameItem::Tag(Tag::Start(e, _)) if object.is_none() && e.is::<PlaceElem>() => {
                    object = e.location();
                    false
                }
                FrameItem::Tag(Tag::End(at, ..)) if object == Some(*at) => {
                    object = None;
                    false
                }
                FrameItem::Text(t) => {
                    !invisible(&t.text) && end.is_some_and(|end| y - t.size.to_pt() * 0.35 > end)
                }
                FrameItem::Group(g) => {
                    let end = if marked(&g.frame) {
                        Some(y + g.frame.height().to_pt())
                    } else {
                        end
                    };
                    walk(&g.frame, y, end)
                }
                _ => false,
            }
        })
    }
    doc.pages().iter().any(|p| walk(&p.frame, 0.0, None))
}

fn is_zero_width(c: char) -> bool {
    matches!(c, '\u{200b}' | '\u{200c}' | '\u{2060}')
}

/// Yazıda görünen harf yok: boşluklar ve dizerken boş satır, satır sonu, resim için konan harfler.
pub(crate) fn invisible(t: &str) -> bool {
    t.chars().all(|c| c.is_whitespace() || is_zero_width(c))
}

/// Bitmiş sayfayı beklerken az yer tutsun: motorun iç işaretleri atılır, yalnız taşıma yapan
/// gruplar düzleştirilir. Görünüm değişmez.
pub(crate) fn compact(page: &Page) -> Page {
    fn walk(from: &Frame, at: Point, to: &mut Vec<(Point, FrameItem)>) {
        for (pos, item) in from.items() {
            let pos = at + *pos;
            match item {
                FrameItem::Tag(_) => {}
                FrameItem::Group(g) if g.transform == Transform::identity() && g.clip.is_none() => {
                    walk(&g.frame, pos, to);
                }
                FrameItem::Group(g) => {
                    let mut inner = Frame::new(g.frame.size(), g.frame.kind());
                    let mut items = vec![];
                    walk(&g.frame, Point::zero(), &mut items);
                    if items.is_empty() {
                        continue;
                    }
                    inner.push_multiple(items);
                    let mut group = GroupItem::new(inner);
                    group.transform = g.transform;
                    group.clip = g.clip.clone();
                    to.push((pos, FrameItem::Group(group)));
                }
                other => to.push((pos, other.clone())),
            }
        }
    }
    let mut items = vec![];
    walk(&page.frame, Point::zero(), &mut items);
    let mut frame = Frame::new(page.frame.size(), page.frame.kind());
    frame.push_multiple(items);
    Page {
        frame,
        ..page.clone()
    }
}

/// Ayrı dizilmiş sayfaları tek belge yapar; `over`ın sayfaları sırayla üstlerine konur.
pub(crate) fn join(mut pages: Vec<Page>, over: Option<&PagedDocument>) -> PagedDocument {
    for (p, o) in pages.iter_mut().zip(over.iter().flat_map(|d| d.pages())) {
        p.frame.push_frame(Point::zero(), o.frame.clone());
    }
    PagedDocument::new(pages.into_iter().collect(), Default::default())
}

/// Görünen harf mi: boşluklar, birleştiriciler, biçim seçiciler ve özel alan sayılmaz.
fn drawable(c: char) -> bool {
    !c.is_whitespace()
        && !c.is_control()
        && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e000}'..='\u{f8ff}' | '\u{e0000}'..)
}

/// Sağdan sola yazılan harf ya da yön işareti.
pub(crate) fn is_rtl(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'
        | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

/// Typst dizge değişmezi.
pub(crate) fn lit(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn pt(v: f64) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let mut s = String::new();
    let _ = write!(s, "{v:.3}pt");
    s
}

/// `RRGGBB` → Typst rengi.
pub(crate) fn rgb(hex: &str) -> Option<String> {
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("rgb(\"#{hex}\")"))
}

/// Elimizde olmayan ve harf genişlikleri de bilinmeyen (`faces`) yazı tipinin yerine konanı asıl
/// genişliğe yaklaştırır: harf başına eklenen aralık, em. Karşılaştırmalar gerçek Word çıktısındandır.
pub(crate) fn fit_font(name: &str, bold: bool, fonts: &Fonts) -> f64 {
    if fonts.has(name) || fonts.alike(name).is_some() {
        return 0.0;
    }
    match name.to_lowercase().as_str() {
        "aptos" => 0.021,
        "aptos display" if bold => 0.003,
        "aptos display" => -0.010,
        "georgia" if bold => 0.05,
        "georgia" => 0.042,
        "garamond" => -0.025,
        "palatino linotype" | "book antiqua" => 0.04,
        "century gothic" => 0.03,
        "trebuchet ms" => 0.006,
        "consolas" => -0.05,
        "comic sans ms" => 0.07,
        _ => 0.0,
    }
}

/// ODT çevirisinin işaretlere (madde imi, kutu …) verdiği yazı tipi adı. Eldekiler içinde
/// LibreOffice'in işaretlerine en çok Liberation Sans'ınkiler benzer.
pub(crate) const SYMBOLS: &str = "pfSymbols";

/// Office yazı tipi → elimizdeki karşılığı ve bunun aynı genişlikte (ya da kendisi) olup olmadığı.
pub(crate) fn map_font(name: &str, fonts: &Fonts) -> (String, bool) {
    if fonts.has(name) {
        return (name.to_owned(), true);
    }
    if name == SYMBOLS {
        return ("Liberation Sans".into(), true);
    }
    if let Some(f) = fonts.alike(name) {
        return (f.clone(), f.ends_with(OWN) || fonts.borrowed.contains(f));
    }
    let lower = name.to_lowercase();
    let exact = match lower.as_str() {
        "calibri" | "calibri light" => Some("Carlito"),
        "cambria" => Some("Caladea"),
        "arial" | "helvetica" | "arimo" | "arial unicode ms" => Some("Liberation Sans"),
        "arial narrow" | "liberation sans narrow" => Some("Pathfinder Narrow Sans"),
        "times new roman" | "times" | "tinos" => Some("Liberation Serif"),
        "courier new" | "courier" | "cousine" => Some("Liberation Mono"),
        _ => None,
    };
    if let Some(f) = exact {
        return (f.to_owned(), true);
    }
    let any = |keys: &[&str]| keys.iter().any(|k| lower.contains(k));
    let word = |keys: &[&str]| lower.split([' ', '-']).any(|w| keys.contains(&w));
    let near = if any(&["consol", "typewriter"]) || word(&["mono", "code", "terminal"]) {
        "Liberation Mono"
    } else if any(&[
        "roman",
        "garamond",
        "georgia",
        "book antiqua",
        "palatino",
        "century",
        "serif",
        "didot",
        "bodoni",
        "minion",
        "constantia",
    ]) && !lower.contains("sans")
        && !lower.contains("century gothic")
    {
        "Liberation Serif"
    } else if any(&[
        "segoe ui",
        "tahoma",
        "trebuchet",
        "helvet",
        "century gothic",
        "tw cen",
        "microsoft sans",
        "lucida sans",
        "open sans",
        "roboto",
        "nimbus sans",
    ]) {
        "Liberation Sans"
    } else if any(&["verdana", "dejavu"]) {
        "DejaVu Sans"
    } else {
        "Carlito"
    };
    (near.to_owned(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 300.000 boş paragraf (4 KB'lık DOCX) 3 GB'ı aşıp düşüyordu; şimdi başlamadan söylenir.
    #[test]
    fn code_too_long_to_lay_out_is_refused() {
        let fonts = Fonts::from_data([]);
        let run = |n: usize| layout(" ".repeat(n), &fonts, &Images::new()).err();
        assert_eq!(run(MAX_SOURCE + 1), Some(OfficeError::TooLarge));
        assert_eq!(run(10), None);
    }

    #[test]
    fn only_the_pictures_of_the_code_are_used() {
        let one = Bytes::new(vec![1u8]);
        let all: Images = ["a.png", "b.jpg", "c.svg"]
            .map(|n| (n.to_owned(), one.clone()))
            .into();
        let code = r#"#image("b.jpg", width: 1pt)#text("c.svg")#image("yok.png")"#;
        assert_eq!(
            used(&all, [code]).into_keys().collect::<Vec<_>>(),
            ["b.jpg"]
        );
    }

    #[test]
    fn narrow_font_has_the_widths_of_arial_narrow() {
        let fonts = Fonts::bundled();
        let (narrow, same_width) = map_font("Arial Narrow", &fonts);
        assert!(same_width && fonts.has(&narrow), "{narrow}");
        for bold in [false, true] {
            for text in ["Handgloves", "Şirket ığüöç İĞÜÖÇ", "1.234,56 €"] {
                let ratio =
                    fonts.width(&narrow, bold, text) / fonts.width("Liberation Sans", bold, text);
                assert!((ratio - 0.82).abs() < 0.002, "{text}: {ratio}");
            }
        }
    }

    #[test]
    fn every_mapped_family_is_bundled() {
        let fonts = Fonts::bundled();
        for name in [
            "Calibri",
            "Cambria",
            "Arial",
            "Arial Narrow",
            "Times New Roman",
            "Courier New",
            "Consolas",
            "Georgia",
            "Segoe UI",
            "Verdana",
            "Bilinmeyen",
        ] {
            assert!(fonts.has(&map_font(name, &fonts).0), "{name}");
        }
    }

    /// Etiketleri kurulamayan ya da kurulurken düşen belge etiketsiz yazılır.
    #[test]
    fn a_failure_in_the_tags_does_not_cost_the_file() {
        let write = |how: fn() -> Result<Vec<u8>, OfficeError>| {
            with_tags(|tagged| if tagged { how() } else { Ok(vec![2]) })
        };
        assert_eq!(write(|| Ok(vec![1])).unwrap(), [1]);
        assert_eq!(write(|| Err(OfficeError::Encode)).unwrap(), [2]);
        assert_eq!(write(|| panic!("etiket")).unwrap(), [2]);
        assert!(with_tags(|_| Err(OfficeError::Encode)).is_err());
    }

    /// Bilinmeyen harflerin önünde, her yazı tipinde bir kez, görünmeyen bir boşluk vardır.
    #[test]
    fn unknown_letters_keep_their_text() {
        let fonts = Fonts::bundled();
        let page = |text: &str| {
            let source = format!(
                "#set text(font: \"Carlito\")\n#text({0})\n#text(weight: \"bold\", {0})\n#text({0})",
                lit(text)
            );
            layout(source, &fonts, &Images::new()).unwrap()
        };
        let doc = page("a하천");
        let safe = guard_unknown(&doc).unwrap();
        let first: Vec<_> = safe.pages()[0]
            .frame
            .items()
            .map_while(|(_, i)| match i {
                FrameItem::Text(t) if t.text == " " => Some((t.glyphs[0].id, t.font.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(first.len(), 2);
        assert!(first.iter().all(|f| f.0 == 0) && first[0].1 != first[1].1);
        assert!(guard_unknown(&page("abc")).is_none());
        for tagged in [true, false] {
            assert!(export(&doc, tagged).unwrap().starts_with(b"%PDF"));
        }
    }
}
