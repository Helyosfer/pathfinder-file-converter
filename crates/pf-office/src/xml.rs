//! OOXML için küçük XML yardımcıları. Ad alanları yerel ada indirgenir: "strict" ve "transitional"
//! dosyalar farklı adresler kullanır ama öğe adları aynıdır.

use roxmltree::{Document, Node, ParsingOptions};

use crate::OfficeError;

/// DTD kapalıdır: varlık açılımıyla şişen dosyalar (billion laughs) reddedilir.
pub(crate) fn parse(text: &str) -> Result<Document<'_>, OfficeError> {
    let opts = ParsingOptions {
        allow_dtd: false,
        nodes_limit: 40_000_000,
        ..Default::default()
    };
    Document::parse_with_options(text, opts).map_err(|e| match e {
        roxmltree::Error::NodesLimitReached => OfficeError::TooLarge,
        _ => OfficeError::Decode,
    })
}

/// Ondalık öznitelik. `NaN` ve `inf` de geçerli birer `f64` yazımıdır; genişlik hesabına girerlerse
/// `clamp` panikler. Office'in ölçüleri bu sınırın çok altındadır (EMU dahil).
pub(crate) fn real(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok().filter(|v| v.abs() <= 1e10)
}

/// `n` varsa, `name` adlı çocukları.
pub(crate) fn kids_of<'a, 'i: 'a>(
    n: Option<Node<'a, 'i>>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'i>> {
    n.into_iter()
        .flat_map(|n| n.children())
        .filter(move |c| c.is_element() && c.tag_name().name() == name)
}

pub(crate) trait NodeExt<'a, 'i: 'a> {
    fn local(&self) -> &'i str;
    fn kid(&self, name: &str) -> Option<Node<'a, 'i>>;
    fn kids(&self, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>>;
    /// Ad alanından bağımsız öznitelik (`w:val`, `r:id`).
    fn attr(&self, name: &str) -> Option<&'a str>;
    /// `<x w:val="…"/>` çocuğunun değeri.
    fn val(&self, name: &str) -> Option<&'a str>;
    /// Açık/kapalı çocuk: yoksa `None`; `val` yoksa ya da doğruysa `true`.
    fn flag(&self, name: &str) -> Option<bool>;
    fn find(&self, name: &str) -> Option<Node<'a, 'i>>;
}

impl<'a, 'i: 'a> NodeExt<'a, 'i> for Node<'a, 'i> {
    fn local(&self) -> &'i str {
        // `tag_name` belgenin ömrüne bağlı bir değer döndürür.
        self.tag_name().name()
    }

    fn kid(&self, name: &str) -> Option<Node<'a, 'i>> {
        self.children()
            .find(|n| n.is_element() && n.tag_name().name() == name)
    }

    fn kids(&self, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
        self.children()
            .filter(move |n| n.is_element() && n.tag_name().name() == name)
    }

    fn attr(&self, name: &str) -> Option<&'a str> {
        self.attributes()
            .find(|a| a.name() == name)
            .map(|a| a.value())
    }

    fn val(&self, name: &str) -> Option<&'a str> {
        self.kid(name)?.attr("val")
    }

    fn flag(&self, name: &str) -> Option<bool> {
        let k = self.kid(name)?;
        Some(!matches!(k.attr("val"), Some("0" | "false" | "off")))
    }

    fn find(&self, name: &str) -> Option<Node<'a, 'i>> {
        self.descendants()
            .find(|n| n.is_element() && n.tag_name().name() == name)
    }
}
