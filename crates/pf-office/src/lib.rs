//! Office ve OpenDocument belgelerini başka program olmadan çevirme: XLSX → CSV/PDF, DOCX ve ODT →
//! PDF/EPUB, PPTX ve ODS → PDF.
//!
//! Belge paketinden okunur (ODT önce bellekte DOCX olur), Typst'in dizgi motoruna verilir. Motor ağa, diske ve paketlere
//! erişemez (`typeset::OfficeWorld`); makro kodu hiç okunmaz, dış bağlantılar hiç açılmaz.
//! Çıktıda karşılığı olmayan içerik sessizce atlanmaz, [`Warning`] olarak bildirilir.

mod computer;
mod docx;
mod drawing;
mod faces;
mod glyph;
mod lookalike;
mod odf;
mod package;
mod pptx;
mod typeset;
mod warning;
mod xlsx;
mod xml;

pub use docx::epub::{Chapter, ChapterLayout, ChapterList, EbookOptions, EbookPreview};
pub use typeset::Fonts;
pub use warning::Warning;
pub use xlsx::csv::CsvSheet;

/// İletiler dosya yolu ya da dosya içeriği taşımaz.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum OfficeError {
    #[error("the file is damaged or uses an unsupported variant")]
    Decode,
    #[error("the document is password protected")]
    Encrypted,
    #[error("the document is too large")]
    TooLarge,
    #[error("the document has nothing to convert")]
    Empty,
    #[error("the result could not be encoded")]
    Encode,
}

/// Sayı ve tarihlerin yazılışı. Excel bunu dosyaya değil bilgisayarın bölge ayarına yazar; bu
/// yüzden çağıran söyler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Locale {
    #[default]
    En,
    Tr,
}

/// Hücrelerin kâğıttaki ölçüsü.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cells {
    /// Excel'in yazdırdığı gibi.
    #[default]
    Excel,
    /// LibreOffice'inkiler ve onun atladığı boş sayfalar: yalnız onunla karşılaştırırken.
    LibreOffice,
}

/// Yazdırma bilgisi. Dosya adı, tarih ve saat üst ve alt bilgi alanları içindir; boşsa alan
/// yazılmaz.
#[derive(Debug, Clone, Copy, Default)]
pub struct Printing<'a> {
    pub file: &'a str,
    pub now: Option<Moment>,
    pub cells: Cells,
}

/// Yerel tarih ve saat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Moment {
    /// Excel'in tarih sayısı: 30 Aralık 1899'dan beri gün, saat kesir olarak.
    fn serial(self) -> f64 {
        let (y, m) = (i64::from(self.year), i64::from(self.month.clamp(1, 12)));
        // Mart'la başlayan yılda artık gün sondadır.
        let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
        let days = 365 * y + y.div_euclid(4) - y.div_euclid(100)
            + y.div_euclid(400)
            + (153 * m + 2) / 5
            + i64::from(self.day)
            - 693_900;
        let seconds = self.hour * 3600 + self.minute * 60 + self.second;
        days as f64 + f64::from(seconds) / 86_400.0
    }
}

#[derive(Debug)]
pub struct Rendered {
    pub pdf: Vec<u8>,
    pub pages: usize,
    pub warnings: Vec<Warning>,
}

#[derive(Debug)]
pub struct Ebook {
    pub epub: Vec<u8>,
    /// İçindekiler'deki bölüm sayısı.
    pub chapters: usize,
    pub warnings: Vec<Warning>,
}

#[derive(Debug)]
pub struct CsvOutput {
    pub sheets: Vec<CsvSheet>,
    pub warnings: Vec<Warning>,
}

/// Görünen her sayfa için bir CSV (UTF-8). Türkçe Excel `;` ve ondalık virgül, İngilizce Excel `,`
/// ve ondalık nokta bekler.
pub fn xlsx_to_csv(data: &[u8], locale: Locale) -> Result<CsvOutput, OfficeError> {
    xlsx::csv::convert(data, locale)
}

pub fn xlsx_to_pdf(data: &[u8], locale: Locale, fonts: &Fonts) -> Result<Rendered, OfficeError> {
    print_xlsx(data, locale, fonts, Printing::default())
}

/// `xlsx_to_pdf`; üst ve alt bilgi alanları da dolar.
pub fn print_xlsx(
    data: &[u8],
    locale: Locale,
    fonts: &Fonts,
    printing: Printing,
) -> Result<Rendered, OfficeError> {
    xlsx::pdf::convert(data, locale, fonts, printing)
}

/// `name`: belgede başlık yoksa kitabın adı.
pub fn docx_to_epub(data: &[u8], name: &str, opts: &EbookOptions) -> Result<Ebook, OfficeError> {
    docx::epub::convert(data, name, opts)
}

/// E-kitap ayarlarının belgeden önerilen ilk hâli ve her bölme biçiminde bulunan bölümler.
pub fn docx_ebook_preview(data: &[u8], name: &str) -> Result<EbookPreview, OfficeError> {
    docx::epub::preview(data, name)
}

pub fn docx_to_pdf(data: &[u8], fonts: &Fonts) -> Result<Rendered, OfficeError> {
    docx::convert(data, fonts)
}

/// Her slayt bir sayfa, tam slayt boyunda. Gizli slaytlar atlanır.
pub fn pptx_to_pdf(data: &[u8], fonts: &Fonts) -> Result<Rendered, OfficeError> {
    pptx::convert(data, fonts, None)
}

/// `pptx_to_pdf`; kendiliğinden yenilenen tarihler `now` olur (PowerPoint yazdırdığı günü basar).
pub fn print_pptx(
    data: &[u8],
    fonts: &Fonts,
    now: Option<Moment>,
) -> Result<Rendered, OfficeError> {
    pptx::convert(data, fonts, now)
}

/// Bellekte DOCX'e çevrilmiş ODT; `docx_to_*` ile kullanılır.
pub struct Docx {
    pub data: Vec<u8>,
    /// Çeviride kaybolan ya da değişen şeyler; sonraki adımınkilere eklenir.
    pub warnings: Vec<Warning>,
}

/// ODT, OTT ve düz XML (`.fodt`) belge → DOCX.
pub fn odt_to_docx(data: &[u8]) -> Result<Docx, OfficeError> {
    let c = odf::text::to_docx(data)?;
    Ok(Docx {
        data: c.data,
        warnings: c.warnings,
    })
}

/// Parolalı OpenDocument mı? Yalnız belgenin bildirimine bakar.
pub fn odf_encrypted(data: &[u8]) -> bool {
    odf::encrypted(data)
}

pub fn odt_to_pdf(data: &[u8], fonts: &Fonts) -> Result<Rendered, OfficeError> {
    let d = odt_to_docx(data)?;
    let mut out = docx::convert(&d.data, fonts)?;
    out.warnings = merged(d.warnings, out.warnings);
    Ok(out)
}

/// `name`: belgede başlık yoksa kitabın adı.
pub fn odt_to_epub(data: &[u8], name: &str, opts: &EbookOptions) -> Result<Ebook, OfficeError> {
    let d = odt_to_docx(data)?;
    let mut out = docx::epub::convert(&d.data, name, opts)?;
    out.warnings = merged(d.warnings, out.warnings);
    Ok(out)
}

/// ODS, OTS ve düz XML (`.fods`) hesap tablosu. `locale`: görünen yazısı dosyada olmayan sayılar
/// için.
pub fn ods_to_pdf(data: &[u8], locale: Locale, fonts: &Fonts) -> Result<Rendered, OfficeError> {
    odf::sheet::to_pdf(data, locale, fonts)
}

fn merged(a: Vec<Warning>, b: Vec<Warning>) -> Vec<Warning> {
    let all: std::collections::BTreeSet<Warning> = a.into_iter().chain(b).collect();
    all.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moments_are_excel_dates() {
        let at = |year, month, day, hour| Moment {
            year,
            month,
            day,
            hour,
            minute: 0,
            second: 0,
        };
        assert_eq!(at(1900, 3, 1, 0).serial(), 61.0);
        assert_eq!(at(2026, 12, 23, 12).serial(), 46379.5);
        assert_eq!(at(2024, 2, 29, 0).serial(), 45351.0);
    }
}
