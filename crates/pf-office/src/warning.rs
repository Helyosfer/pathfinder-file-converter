use std::collections::BTreeSet;

/// Belgede olup çıktıda olmayan ya da değişen şeyler. Arayüz `code()` değerini çevirir; hiçbir
/// değer belge içeriği taşımaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Warning {
    Chart,
    Diagram,
    /// Çizilmiş şekil (ok, kutu). İçindeki yazı varsa akışa alınır.
    Shape,
    /// Metin kutusunun yazısı çıktıda var, yeri farklı.
    TextBox,
    /// Çok derindeki tablo; yazısı çıktıda paragraflar hâlinde.
    Nesting,
    /// Genişlikleri farklı gazete sütunları; eşit genişlikte dizildi.
    Columns,
    /// Yüzen resim, yazının arasına alındı.
    FloatingImage,
    /// EMF/WMF gibi çizilemeyen resim.
    UnsupportedImage,
    /// Belgede değil internette ya da başka dosyada duran resim; açılmadı.
    ExternalImage,
    Equation,
    /// Gömülü nesne (OLE), ActiveX.
    EmbeddedObject,
    /// Gizli yazı, satır, sütun ya da çalışma sayfası; çıktıya alınmadı.
    HiddenContent,
    /// İzlenen silmeler ve yorumlar; çıktıya alınmadı.
    TrackedChanges,
    Comments,
    /// Belgedeki yazı tipi yok; benzeri kullanıldı.
    FontSubstituted,
    ConditionalFormatting,
    /// Formülün son sonucu dosyada kayıtlı değil; hücre boş kaldı.
    FormulaWithoutValue,
    /// Elektronik tablodaki resim.
    SheetImage,
    /// Hiçbir yazı tipimizde olmayan harfler (Çince, Japonca, Korece…); boş kutu görünürler.
    MissingLetters,
    /// Sunumdaki konuşmacı notları; basılmaz.
    SpeakerNotes,
    /// Sunumda adı geçen ama dosyada olmayan slayt.
    Slides,
    /// Film ve ses; yalnız resmi basılır.
    Media,
}

impl Warning {
    pub fn code(self) -> &'static str {
        match self {
            Warning::Chart => "chart",
            Warning::Diagram => "diagram",
            Warning::Shape => "shape",
            Warning::TextBox => "textBox",
            Warning::Nesting => "nesting",
            Warning::Columns => "columns",
            Warning::FloatingImage => "floatingImage",
            Warning::UnsupportedImage => "unsupportedImage",
            Warning::ExternalImage => "externalImage",
            Warning::Equation => "equation",
            Warning::EmbeddedObject => "embeddedObject",
            Warning::HiddenContent => "hiddenContent",
            Warning::TrackedChanges => "trackedChanges",
            Warning::Comments => "comments",
            Warning::FontSubstituted => "fontSubstituted",
            Warning::ConditionalFormatting => "conditionalFormatting",
            Warning::FormulaWithoutValue => "formulaWithoutValue",
            Warning::SheetImage => "sheetImage",
            Warning::MissingLetters => "missingLetters",
            Warning::SpeakerNotes => "speakerNotes",
            Warning::Slides => "slides",
            Warning::Media => "media",
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Warnings(BTreeSet<Warning>);

impl Warnings {
    pub fn add(&mut self, w: Warning) {
        self.0.insert(w);
    }

    pub fn has(&self, w: Warning) -> bool {
        self.0.contains(&w)
    }

    /// Görünmeyen yazı dizildikten sonra: yazı tipinin elde olmadığı söylenmez. `known`: daha önce
    /// görünen bir yazı için söylenmişti.
    pub fn unseen_font(&mut self, known: bool) {
        if !known {
            self.0.remove(&Warning::FontSubstituted);
        }
    }

    pub fn into_vec(self) -> Vec<Warning> {
        self.0.into_iter().collect()
    }
}
