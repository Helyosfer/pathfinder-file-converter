//! E-kitap denemeleri: tek tıkla çıkan kitap, ayarların kitaba geçtiği ve çıkan her kitabın kurallara
//! uyduğu. Belgeler burada üretilir.

use std::fmt::Write as _;
use std::io::{Cursor, Read, Write as _};

use pf_office::{docx_ebook_preview, docx_to_epub, ChapterLayout, EbookOptions, OfficeError};
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

mod denetim;
use denetim::{check, Book};

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

/// Belge paketi. Sıkıştırılmaz: baytları (ve kitabın onlardan üretilen kimliği) sıkıştırıcının
/// sürümüne bağlı kalmasın. Paketi hazırlayan sistem de sabittir: `zip` onu her sistemde başka yazar.
fn pack(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let how = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .system(zip::System::Unix);
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    for (n, b) in parts {
        z.start_file(*n, how).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// `(numara, tür, hedef)`; hedef `http` ya da `mailto` ile başlıyorsa dış bağlantıdır.
fn rels(list: &[(&str, &str, &str)]) -> Vec<u8> {
    let body = list
        .iter()
        .fold(String::new(), |mut o, (id, kind, target)| {
            let low = target.to_lowercase();
            let mode = if low.starts_with("http") || low.starts_with("mailto") {
                r#" TargetMode="External""#
            } else {
                ""
            };
            let _ = write!(
                o,
                r#"<Relationship Id="{id}" Type="http://x/{kind}" Target="{target}"{mode}/>"#
            );
            o
        });
    format!("<Relationships>{body}</Relationships>").into_bytes()
}

/// Gövdesi, ilişkileri ve ek parçaları verilen belge.
fn docx(body: &str, links: &[(&str, &str, &str)], parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut all = vec![
        (
            "_rels/.rels",
            rels(&[
                ("a", "officeDocument", "word/document.xml"),
                ("b", "core-properties", "docProps/core.xml"),
            ]),
        ),
        ("word/_rels/document.xml.rels", rels(links)),
        (
            "word/document.xml",
            format!("<w:document {NS}><w:body>{body}</w:body></w:document>").into_bytes(),
        ),
    ];
    all.extend(parts.iter().map(|(n, b)| (*n, b.clone())));
    pack(&all)
}

fn para(ppr: &str, text: &str) -> String {
    let p = if ppr.is_empty() {
        String::new()
    } else {
        format!("<w:pPr>{ppr}</w:pPr>")
    };
    format!(r#"<w:p>{p}<w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

fn style(id: &str) -> String {
    format!(r#"<w:pStyle w:val="{id}"/>"#)
}

const BREAK: &str = r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#;

/// Satır içi resim; `cx` EMU.
fn picture(id: &str, cx: u32) -> String {
    format!(
        r#"<w:p><w:r><w:drawing><wp:inline xmlns:wp="p"><wp:extent cx="{cx}" cy="9525"/><wp:docPr id="1" name="r" descr="Bir &quot;resim&quot;"/><a:graphic xmlns:a="a"><a:graphicData><pic:pic xmlns:pic="i"><pic:blipFill><a:blip r:embed="{id}"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
    )
}

/// 1×1 PNG. Baytları sabittir; kayıtlı kitap resim kodlayıcısının sürümüne bağlı kalmaz.
const DOT: &[u8] = &[
    0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0,
    0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 13, b'I', b'D', b'A', b'T', 0x78, 0x9c,
    0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0, 0, 0, 0, b'I',
    b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
];

/// Siteden yapıştırılmış hikâye: başta kapak resmi, hiç başlık biçimi yok.
fn pasted_story() -> Vec<u8> {
    let body = [
        picture("k", 2_000_000),
        para(r#"<w:jc w:val="center"/>"#, "Kayıp Şehrin Işıkları"),
        para("", "BÖLÜM 1: Kaçış"),
        para("", "İlk &lt;gün&gt; &amp; gece"),
        "<w:p/>".into(),
        para("", "Sonra"),
        para(r#"<w:jc w:val="center"/>"#, "***"),
        BREAK.into(),
        para("", "Yeni sayfa, aynı bölüm"),
        para("", "Bölüm 2"),
        para(r#"<w:ind w:firstLine="720"/>"#, "Girintili satır"),
        para(r#"<w:pageBreakBefore/>"#, "Sayfa başı"),
        para("", "Epilog: Yıllar Sonra"),
        para("", "Son"),
    ]
    .concat();
    docx(
        &body,
        &[("k", "image", "media/kapak.png")],
        &[("word/media/kapak.png", DOT.to_vec())],
    )
}

/// Biçemleri, numaralı başlıkları, dipnotu, tablosu, bağlantıları olan belge.
fn styled_book() -> Vec<u8> {
    let styles = format!(
        r#"<w:styles {NS}><w:docDefaults><w:rPrDefault><w:rPr><w:lang w:val="tr-TR"/></w:rPr></w:rPrDefault></w:docDefaults>
        <w:style w:type="paragraph" w:default="1" w:styleId="Normal"/>
        <w:style w:type="paragraph" w:styleId="Title"><w:pPr><w:jc w:val="center"/></w:pPr><w:rPr><w:b/></w:rPr></w:style>
        <w:style w:type="paragraph" w:styleId="H1"><w:pPr><w:outlineLvl w:val="0"/><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr><w:rPr><w:b/></w:rPr></w:style>
        <w:style w:type="paragraph" w:styleId="H2"><w:pPr><w:outlineLvl w:val="1"/><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr></w:style>
        <w:style w:type="paragraph" w:styleId="H3"><w:pPr><w:outlineLvl w:val="2"/></w:pPr></w:style>
        <w:style w:type="character" w:styleId="Vurgu"><w:rPr><w:i/></w:rPr></w:style></w:styles>"#
    );
    let numbering = format!(
        r#"<w:numbering {NS}><w:abstractNum w:abstractNumId="7"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2"/></w:lvl></w:abstractNum>
        <w:abstractNum w:abstractNumId="8"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl></w:abstractNum>
        <w:num w:numId="1"><w:abstractNumId w:val="7"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="8"/></w:num></w:numbering>"#
    );
    let note = |id: &str, kind: &str, t: &str| {
        format!(
            r#"<w:{kind} w:id="{id}">{}{}</w:{kind}>"#,
            para("", t),
            para("", "ikinci satır")
        )
    };
    let footnotes = format!(
        r#"<w:footnotes {NS}>{}{}</w:footnotes>"#,
        note("2", "footnote", "açıklama"),
        note("3", "footnote", "başka")
    );
    let endnotes = format!(
        r#"<w:endnotes {NS}>{}</w:endnotes>"#,
        note("2", "endnote", "son not")
    );
    let run = |rpr: &str, t: &str| {
        format!(r#"<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space="preserve">{t}</w:t></w:r>"#)
    };
    let emphasis = format!(
        r#"<w:p>{}{}{}{}{}{}{}{}{}<w:r><w:tab/><w:noBreakHyphen/><w:softHyphen/><w:br/></w:r><w:r><w:sym w:font="Wingdings" w:char="F0E0"/></w:r><w:r><w:t>  kırpılır  </w:t></w:r></w:p>"#,
        run("", "düz "),
        run("<w:b/>", "kalın "),
        run("<w:b/><w:i/>", "eğik"),
        run(r#"<w:u w:val="single"/>"#, " altı çizili"),
        run("<w:strike/>", " silik"),
        run(r#"<w:vertAlign w:val="superscript"/>"#, "2"),
        run("<w:smallCaps/>", " küçük"),
        run(r#"<w:caps/>"#, " iğne ılık"),
        run(r#"<w:rStyle w:val="Vurgu"/>"#, " biçem"),
    );
    let links = r#"<w:p><w:hyperlink r:id="w"><w:r><w:rPr><w:u w:val="single"/></w:rPr><w:t>site</w:t></w:r></w:hyperlink><w:r><w:t xml:space="preserve"> </w:t></w:r><w:hyperlink w:anchor="son"><w:r><w:t>ileri</w:t></w:r></w:hyperlink><w:hyperlink w:anchor="yok"><w:r><w:t>kayıp</w:t></w:r></w:hyperlink><w:hyperlink r:id="f"><w:r><w:t>posta</w:t></w:r></w:hyperlink></w:p>"#;
    let notes = r#"<w:p><w:r><w:t>Notlu</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r><w:r><w:t xml:space="preserve"> yazı</w:t></w:r><w:r><w:endnoteReference w:id="2"/></w:r></w:p>"#;
    let cell = |pr: &str, t: &str| {
        format!(
            r#"<w:tc><w:tcPr><w:tcW w:w="1000" w:type="dxa"/>{pr}</w:tcPr>{}</w:tc>"#,
            para("", t)
        )
    };
    let table = format!(
        r#"<w:tbl><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/></w:tblGrid><w:tr><w:trPr><w:tblHeader/></w:trPr>{}{}</w:tr><w:tr>{}{}{}</w:tr><w:tr>{}{}{}</w:tr></w:tbl>"#,
        cell(r#"<w:gridSpan w:val="2"/>"#, "İki sütun"),
        cell("", "Tek"),
        cell(r#"<w:vMerge w:val="restart"/>"#, "Uzun"),
        cell("", "a &amp; b"),
        cell("", "c"),
        cell("<w:vMerge/>", ""),
        cell("", "d"),
        cell("", "e"),
    );
    let text_box = format!(
        r#"<w:p><w:r><w:t>Kutulu</w:t></w:r><w:r><w:pict><v:shape xmlns:v="v"><v:textbox><w:txbxContent>{}</w:txbxContent></v:textbox></v:shape></w:pict></w:r></w:p>"#,
        para("", "kutu yazısı")
    );
    let hidden = r#"<w:p><w:r><w:t>kalan</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>gizli</w:t></w:r><w:del><w:r><w:delText>silinen</w:delText></w:r></w:del><w:ins><w:r><w:t xml:space="preserve"> eklenen</w:t></w:r></w:ins></w:p>"#;
    let ruby = r#"<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:ruby><w:rt><w:r><w:t>oku</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>yaz</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>"#;
    let body = [
        para(&style("Title"), "Kitabın &amp; Adı"),
        para(r#"<w:jc w:val="right"/>"#, "ithaf"),
        para(&style("H1"), "Giriş"),
        emphasis,
        para(&style("H2"), "Alt başlık"),
        links.into(),
        notes.into(),
        para(&style("H3"), "En alt"),
        table,
        para(&style("H1"), "Gelişme"),
        para(
            r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr>"#,
            "madde",
        ),
        text_box,
        hidden.into(),
        picture("r", 4_000_000),
        picture("r", 400),
        "<w:p/>".into(),
        ruby.into(),
        BREAK.into(),
        r#"<w:p><w:bookmarkStart w:id="1" w:name="son"/><w:r><w:t>varış</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>"#.into(),
        para(&style("H2"), "Kapanış"),
        r#"<w:p><w:r><w:t>Bitti</w:t></w:r><w:r><w:footnoteReference w:id="3"/></w:r></w:p>"#.into(),
        r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:left="1417" w:right="1417"/></w:sectPr>"#.into(),
    ]
    .concat();
    let core = r#"<cp:coreProperties xmlns:cp="c" xmlns:dc="d"><dc:title>Eski ad</dc:title><dc:creator>Çağla Yılmaz</dc:creator></cp:coreProperties>"#;
    docx(
        &body,
        &[
            ("s", "styles", "styles.xml"),
            ("n", "numbering", "numbering.xml"),
            ("fn", "footnotes", "footnotes.xml"),
            ("en", "endnotes", "endnotes.xml"),
            ("w", "hyperlink", "https://example.com/?a=1&amp;b=2"),
            ("f", "hyperlink", "dosya.docx"),
            ("r", "image", "media/r.png"),
        ],
        &[
            ("word/styles.xml", styles.into_bytes()),
            ("word/numbering.xml", numbering.into_bytes()),
            ("word/footnotes.xml", footnotes.into_bytes()),
            ("word/endnotes.xml", endnotes.into_bytes()),
            ("word/media/r.png", DOT.to_vec()),
            ("docProps/core.xml", core.as_bytes().to_vec()),
        ],
    )
}

/// Başlığı, biçemi, dili olmayan düz yazı.
fn plain_text() -> Vec<u8> {
    docx(
        &[para("", "Yalnız yazı."), para("", "İkinci satır.")].concat(),
        &[],
        &[],
    )
}

struct Entry {
    name: String,
    stored: bool,
    data: Vec<u8>,
}

fn unpack(epub: &[u8]) -> Vec<Entry> {
    let mut z = zip::ZipArchive::new(Cursor::new(epub)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut data = vec![];
            f.read_to_end(&mut data).unwrap();
            Entry {
                name: f.name().unwrap().to_string(),
                stored: f.compression() == CompressionMethod::Stored,
                data,
            }
        })
        .collect()
}

/// Kitabın bütün dosyaları tek metinde. Yazılma anı dışında her bayt karşılaştırılır; resimlerin
/// yalnız boyu ve özeti yazılır.
fn dump(epub: &[u8]) -> String {
    let mut out = String::new();
    for e in unpack(epub) {
        let how = if e.stored { "stored" } else { "deflated" };
        let _ = writeln!(out, "--- {} ({how}, {} bayt)", e.name, e.data.len());
        match std::str::from_utf8(&e.data) {
            Ok(t) => {
                let at = t.find("dcterms:modified\">").map(|i| i + 18);
                let t = match at {
                    Some(i) => format!("{}ZAMAN{}", &t[..i], &t[i + 20..]),
                    None => t.to_owned(),
                };
                out += &t;
                if !t.ends_with('\n') {
                    out += "\n";
                }
            }
            Err(_) => {
                let sum = e.data.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                    (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
                });
                let _ = writeln!(out, "ikili {sum:016x}");
            }
        }
    }
    out
}

/// Tek tıkla çıkan kitabın her baytı kayıtlıdır, farkında olmadan değişmez. Bilerek değiştirilirse:
/// `PF_GOLDEN=1 cargo test -p pf-office --test ebook`.
#[test]
fn the_one_click_book_is_the_recorded_one() {
    let mut all = String::new();
    for (name, doc, title) in [
        ("yapıştırılmış hikâye", pasted_story(), "Dosya & adı"),
        ("biçemli kitap", styled_book(), "dosya"),
        ("düz yazı", plain_text(), "  "),
    ] {
        let book = docx_to_epub(&doc, title, &EbookOptions::default()).unwrap();
        let _ = writeln!(
            all,
            "=== {name}: {} bölüm, uyarı: {:?}",
            book.chapters, book.warnings
        );
        all += &dump(&book.epub);
    }
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/ekitap-ayarsiz.txt"
    );
    if std::env::var_os("PF_GOLDEN").is_some() {
        std::fs::write(path, &all).unwrap();
    }
    let want = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    for (i, (a, b)) in all.lines().zip(want.lines()).enumerate() {
        assert_eq!(a, b, "satır {}", i + 1);
    }
    assert_eq!(all, want);
}

/// Tek tıkla çıkan kitap, ayar penceresine dokunmadan oluşturulanla bayt bayt aynıdır. Yalnız yazar
/// kendiliğinden girmez: Word onu bilgisayarın hesabından alır, pencerede kişinin gözü önündedir.
fn same_with_one_click(doc: &[u8], name: &str) {
    let p = docx_ebook_preview(doc, name).unwrap();
    let window = EbookOptions {
        title: Some(p.title),
        language: Some(p.language).filter(|l| l != "und"),
        ..EbookOptions::default()
    };
    let write = |o: &EbookOptions| dump(&docx_to_epub(doc, name, o).unwrap().epub);
    let (one, window) = (write(&EbookOptions::default()), write(&window));
    for (a, b) in one.lines().zip(window.lines()) {
        assert_eq!(a, b);
    }
    assert_eq!(one, window);
}

#[test]
fn one_click_gives_the_book_of_the_untouched_window() {
    for (doc, name) in [
        (pasted_story(), "Dosya & adı"),
        (styled_book(), "dosya"),
        (mixed_book(), "dosya"),
        (plain_text(), "  "),
    ] {
        same_with_one_click(&doc, name);
    }
    // Dili yazılmamış belgenin dili yazısından okunur.
    let lang = |doc: &[u8]| {
        let b = book(doc, &EbookOptions::default());
        let at = opf(&b).split_once("<dc:language>").unwrap().1;
        at.split('<').next().unwrap().to_owned()
    };
    let turkish = "O gün şehre kar yağdı ve çocuklar için her şey çok güzeldi. ".repeat(8);
    assert_eq!(lang(&docx(&para("", &turkish), &[], &[])), "tr");
    assert_eq!(lang(&plain_text()), "und");
}

const LAYOUTS: [ChapterLayout; 5] = [
    ChapterLayout::Auto,
    ChapterLayout::TopHeading,
    ChapterLayout::EveryHeading,
    ChapterLayout::PageBreaks,
    ChapterLayout::Single,
];

fn options(chapters: ChapterLayout) -> EbookOptions {
    EbookOptions {
        title: Some("Ad".into()),
        chapters,
        ..EbookOptions::default()
    }
}

/// Kitabı yazar, sıkı denetimden geçirir.
fn book(doc: &[u8], opts: &EbookOptions) -> Book {
    let b = docx_to_epub(doc, "dosya", opts).unwrap();
    check(&b.epub).unwrap_or_else(|e| panic!("{:?}: {e}", opts.chapters))
}

fn page(b: &Book, i: usize) -> String {
    let bytes = &b.files[&format!("OEBPS/{}", b.pages[i])];
    let t = std::str::from_utf8(bytes).unwrap();
    t[t.find("<body").unwrap()..].to_owned()
}

fn names(b: &Book) -> Vec<&str> {
    b.toc.iter().map(|t| t.1.as_str()).collect()
}

fn opf(b: &Book) -> &str {
    std::str::from_utf8(&b.files["OEBPS/content.opf"]).unwrap()
}

/// Üç düzey başlık, biçim verilmesi unutulmuş bir bölüm adı, sayfa sonları ve Word bölümleri.
fn mixed_book() -> Vec<u8> {
    let h = |l: usize, t: &str| para(&format!(r#"<w:outlineLvl w:val="{l}"/>"#), t);
    let section = |kind: &str| {
        format!(
            r#"<w:p><w:pPr><w:sectPr><w:type w:val="{kind}"/></w:sectPr></w:pPr><w:r><w:t>bölümün son satırı</w:t></w:r></w:p>"#
        )
    };
    let body = [
        h(0, "Kitap"),
        para("", "önsöz yazısı"),
        h(1, "Bölüm 1"),
        para("", "bir"),
        BREAK.into(),
        para("", "bir, yeni sayfa"),
        h(2, "Sahne"),
        para("", "iki"),
        para("", "Bölüm 2"),
        para("", "üç"),
        section("nextPage"),
        para("", "dört"),
        section("continuous"),
        h(1, "Bölüm 3"),
        para("<w:pageBreakBefore/>", "beş"),
        r#"<w:sectPr><w:type w:val="nextPage"/></w:sectPr>"#.into(),
    ]
    .concat();
    docx(&body, &[], &[])
}

#[test]
fn title_author_and_language_reach_the_book() {
    let doc = styled_book();
    let b = book(
        &doc,
        &EbookOptions {
            title: Some("  Işık &\n <Gölge> ".into()),
            author: Some("Ayşe \"Kalem\" Öz".into()),
            language: Some("en-GB".into()),
            ..EbookOptions::default()
        },
    );
    assert_eq!(b.title, "Işık & <Gölge>");
    assert_eq!(b.author.as_deref(), Some("Ayşe \"Kalem\" Öz"));
    assert_eq!(b.language, "en-GB");
    let nav = String::from_utf8_lossy(&b.files["OEBPS/nav.xhtml"]);
    assert!(nav.contains("<h1>Contents</h1>"));
    let ncx = String::from_utf8_lossy(&b.files["OEBPS/toc.ncx"]);
    assert!(ncx.contains("<docAuthor><text>Ayşe &quot;Kalem&quot; Öz</text></docAuthor>"));

    // Boş bırakılanı belge belirler; belge bilgilerindeki yazar kendiliğinden yazılmaz.
    let b = book(
        &doc,
        &EbookOptions {
            title: Some(" \n ".into()),
            author: Some("  ".into()),
            language: Some("Türkçe\"/>".into()),
            chapters: ChapterLayout::TopHeading,
            ..EbookOptions::default()
        },
    );
    assert_eq!(
        (b.title.as_str(), b.language.as_str()),
        ("Kitabın & Adı", "tr-TR")
    );
    assert_eq!(b.author, None);
    let all: String = b
        .files
        .values()
        .map(|f| String::from_utf8_lossy(f))
        .collect();
    assert!(!all.contains("Çağla"), "belgedeki yazar adı kitaba geçti");
    // Dil etiketi boş belge.
    let empty = format!(
        r#"<w:styles {NS}><w:docDefaults><w:rPrDefault><w:rPr><w:lang w:val=""/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#
    );
    let doc = docx(
        &para("", "yazı"),
        &[("s", "styles", "styles.xml")],
        &[("word/styles.xml", empty.into_bytes())],
    );
    assert_eq!(book(&doc, &options(ChapterLayout::Auto)).language, "und");
    assert_eq!(docx_ebook_preview(&doc, "x").unwrap().language, "und");
    // Belgede başlık yoksa dosyanın adı.
    assert_eq!(
        book(&mixed_book(), &options(ChapterLayout::Auto)).title,
        "Ad"
    );
    let unnamed = EbookOptions {
        author: Some("A".into()),
        ..EbookOptions::default()
    };
    assert_eq!(book(&mixed_book(), &unnamed).title, "dosya");
}

#[test]
fn every_layout_splits_where_it_says() {
    let doc = mixed_book();
    let run = |l| book(&doc, &options(l));

    // Bugünkü kural: en üst düzey başlık bölümdür, bir alt düzey içindekilerde altında durur; sayfa
    // sonu yeni sayfa açar.
    let b = run(ChapterLayout::Auto);
    assert_eq!(
        b.toc,
        [(0, "Kitap"), (1, "Bölüm 1"), (1, "Bölüm 3")].map(|(d, t)| (d, t.to_owned()))
    );
    assert_eq!(b.pages.len(), 3);

    let b = run(ChapterLayout::TopHeading);
    assert_eq!(names(&b), ["Kitap"]);
    assert_eq!(b.pages.len(), 1);
    // Sayfa sonunun yeri boşlukla belli olur.
    assert!(page(&b, 0).contains("<p class=\"gap\">bir, yeni sayfa</p>"));
    assert!(page(&b, 0).contains("<p class=\"gap\">beş</p>"));

    // Biçimi unutulmuş "Bölüm 2" de bulunur ve öteki bölümlerle aynı düzeydedir.
    let b = run(ChapterLayout::EveryHeading);
    assert_eq!(
        b.toc,
        [
            (0, "Kitap"),
            (1, "Bölüm 1"),
            (2, "Sahne"),
            (1, "Bölüm 2"),
            (1, "Bölüm 3")
        ]
        .map(|(d, t)| (d, t.to_owned()))
    );
    assert_eq!(b.pages.len(), 5);
    assert!(page(&b, 3).contains("<h2 id=\"h3\">Bölüm 2</h2>\n<p>üç</p>"));

    // Sayfa sonu, sayfa başı ve yeni sayfadan başlayan Word bölümü. "Sürekli" bölüm sayfa açmaz.
    let b = run(ChapterLayout::PageBreaks);
    assert_eq!(names(&b), ["Kitap", "bir, yeni sayfa", "Bölüm 3", "beş"]);
    assert_eq!(b.pages.len(), 4);
    assert!(page(&b, 1).contains("üç") && page(&b, 1).contains("dört"));

    let b = run(ChapterLayout::Single);
    assert_eq!(names(&b), ["Ad"]);
    assert_eq!(b.pages.len(), 1);
}

#[test]
fn a_story_without_styles_works_in_every_layout() {
    let doc = pasted_story();
    let found = ["BÖLÜM 1: Kaçış", "Bölüm 2", "Epilog: Yıllar Sonra"];
    for l in [
        ChapterLayout::Auto,
        ChapterLayout::TopHeading,
        ChapterLayout::EveryHeading,
    ] {
        assert_eq!(names(&book(&doc, &options(l))), found, "{l:?}");
    }
    assert_eq!(
        names(&book(&doc, &options(ChapterLayout::PageBreaks))),
        [
            "Kayıp Şehrin Işıkları",
            "Yeni sayfa, aynı bölüm",
            "Sayfa başı"
        ]
    );
    // Hiç sayfa sonu olmayan belge bölünemez: tek parça.
    let b = book(&plain_text(), &options(ChapterLayout::PageBreaks));
    assert_eq!((names(&b), b.pages.len()), (vec!["Ad"], 1));
}

#[test]
fn a_page_break_inside_a_paragraph_splits_it_there() {
    let br = r#"<w:br w:type="page"/>"#;
    let body = format!(
        r#"<w:p><w:r>{br}<w:t>Başta</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>son söz</w:t>{br}<w:t>İkinci sayfa</w:t></w:r><w:r><w:t xml:space="preserve"> sürüyor</w:t></w:r></w:p>
        <w:p><w:r><w:t>üç</w:t></w:r><w:r>{br}</w:r></w:p>
        <w:p><w:r><w:t xml:space="preserve">dört </w:t></w:r><w:hyperlink w:anchor="y"><w:r><w:t>bağ</w:t>{br}<w:t>lantı</w:t></w:r></w:hyperlink></w:p>
        <w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:bookmarkStart w:id="1" w:name="y"/><w:r>{br}</w:r><w:r><w:t>Başlık</w:t></w:r></w:p>
        <w:p><w:r><w:t>***</w:t></w:r></w:p><w:p><w:r>{br}</w:r></w:p><w:p><w:r><w:t>***</w:t></w:r></w:p><w:p><w:r><w:t>{}</w:t></w:r></w:p>"#,
        "uzun bir cümle ".repeat(9)
    );
    let doc = docx(&body, &[], &[]);
    let b = book(&doc, &options(ChapterLayout::PageBreaks));
    assert_eq!(
        names(&b),
        [
            "Başta",
            "İkinci sayfa sürüyor",
            "dört",
            "bağlantı",
            "Başlık",
            "uzun bir cümle uzun bir cümle uzun bir cümle uzun bir cümle…"
        ]
    );
    assert!(page(&b, 0).contains("<p>Başta</p>\n<p><strong>son söz</strong></p>"));
    assert!(page(&b, 1).contains("<p><strong>İkinci sayfa</strong> sürüyor</p>\n<p>üç</p>"));
    assert!(page(&b, 3).contains("<a href=\"bolum-005.xhtml#b0\">bağlantı</a>"));
    // Bölünmeyen kitapta aynı yerler boşlukla ayrılır, yazılar birbirine yapışmaz.
    let b = book(&doc, &options(ChapterLayout::Single));
    assert!(page(&b, 0).contains(
        "<strong>son söz</strong></p>\n<p class=\"gap\"><strong>İkinci sayfa</strong> sürüyor</p>"
    ));
}

#[test]
fn a_note_in_a_chapter_title_stays_with_its_chapter() {
    let reference = |id: u8| format!(r#"<w:r><w:footnoteReference w:id="{id}"/></w:r>"#);
    let body = [
        para(r#"<w:outlineLvl w:val="0"/>"#, "Bir"),
        para("", "yazı"),
        format!(
            r#"<w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:r><w:t>İki</w:t></w:r>{}</w:p>"#,
            reference(1)
        ),
        format!(
            r#"<w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>sayfa başı</w:t></w:r>{}</w:p>"#,
            reference(2)
        ),
    ]
    .concat();
    let notes = format!(
        r#"<w:footnotes {NS}><w:footnote w:id="1">{}</w:footnote><w:footnote w:id="2">{}</w:footnote></w:footnotes>"#,
        // Not içinde not.
        para("", "ilk not").replace(
            "</w:p>",
            r#"<w:r><w:endnoteReference w:id="5"/></w:r></w:p>"#
        ),
        para("", "ikinci not")
    );
    let endnotes = format!(
        r#"<w:endnotes {NS}><w:endnote w:id="5">{}</w:endnote></w:endnotes>"#,
        para("", "nottaki not")
    );
    let doc = docx(
        &body,
        &[("f", "footnotes", "n.xml"), ("e", "endnotes", "e.xml")],
        &[
            ("word/n.xml", notes.into_bytes()),
            ("word/e.xml", endnotes.into_bytes()),
        ],
    );
    for l in LAYOUTS {
        // Sıkı denetim, hedefi başka dosyada kalan bağlantıyı yakalar.
        let b = book(&doc, &options(l));
        assert_eq!(
            b.toc.len(),
            if l == ChapterLayout::Single { 1 } else { 2 },
            "{l:?}"
        );
    }
    let b = book(&doc, &options(ChapterLayout::Auto));
    assert!(page(&b, 1).contains("ilk not") && page(&b, 1).contains("nottaki not"));
    assert!(page(&b, 2).contains("ikinci not"));
}

fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let mut out = Cursor::new(vec![]);
    image::RgbImage::from_pixel(w, h, image::Rgb([90, 30, 60]))
        .write_to(&mut out, image::ImageFormat::Jpeg)
        .unwrap();
    out.into_inner()
}

#[test]
fn a_chosen_cover_opens_the_book() {
    let picture = jpeg(40, 64);
    let mut opts = EbookOptions {
        cover: Some(picture.clone()),
        ..EbookOptions::default()
    };
    let b = book(&pasted_story(), &opts);
    assert_eq!(b.cover, Some(("img/kapak.jpg".into(), "image/jpeg".into())));
    // Olduğu gibi durur: kırpılmaz, yeniden kodlanmaz.
    assert_eq!(b.files["OEBPS/img/kapak.jpg"], picture);
    assert_eq!(b.pages[0], "kapak.xhtml");
    assert!(page(&b, 0).contains("<img src=\"img/kapak.jpg\" alt=\"Cover\" style=\"width:100%\"/>"));
    assert!(opf(&b).contains("<meta name=\"cover\" content=\"cover-image\"/>"));
    assert!(opf(&b).contains("<reference type=\"cover\""));
    // Belgenin kendi resmi yerinde kalır ama kapak sayılmaz.
    assert!(page(&b, 1).contains("img/i0.png"));
    assert_eq!(opf(&b).matches("cover-image\"").count(), 3);

    opts.cover = Some(DOT.to_vec());
    opts.language = Some("tr".into());
    let b = book(&plain_text(), &opts);
    assert_eq!(b.cover, Some(("img/kapak.png".into(), "image/png".into())));
    assert!(page(&b, 0).contains("alt=\"Kapak\""));

    // Resim olmayan kapak kitabı bozmaz, iş hatayla biter.
    opts.cover = Some(b"%PDF-1.7".to_vec());
    assert_eq!(
        docx_to_epub(&plain_text(), "x", &opts).unwrap_err(),
        OfficeError::Decode
    );
}

#[test]
fn the_documents_own_first_picture_stays_the_cover() {
    let doc = pasted_story();
    let b = book(&doc, &options(ChapterLayout::Auto));
    assert_eq!(b.cover, Some(("img/i0.png".into(), "image/png".into())));
    // Eski okuyuculara da bildirilir.
    assert!(opf(&b).contains("<meta name=\"cover\" content=\"i0\"/>"));
    assert_eq!(b.pages[0], "bolum-001.xhtml");
}

#[test]
fn a_changed_book_is_a_new_book() {
    let id = |o: &EbookOptions| {
        let b = book(&plain_text(), o);
        let t = opf(&b);
        t[t.find("urn:uuid:").unwrap()..][..45].to_owned()
    };
    let (plain, named) = (EbookOptions::default(), options(ChapterLayout::Auto));
    let covered = EbookOptions {
        cover: Some(DOT.to_vec()),
        ..named.clone()
    };
    assert_eq!(id(&named), id(&named));
    assert_ne!(id(&plain), id(&named));
    assert_ne!(id(&named), id(&covered));
}

#[test]
fn the_preview_lists_what_the_book_will_have() {
    for doc in [pasted_story(), styled_book(), plain_text(), mixed_book()] {
        let p = docx_ebook_preview(&doc, "dosya").unwrap();
        for l in LAYOUTS {
            let b = book(&doc, &options(l));
            let list = &p.chapters[&l];
            assert_eq!(list.count, list.items.len());
            if list.count == 0 {
                assert_eq!(names(&b), ["Ad"], "{l:?}");
                continue;
            }
            // Otomatik bölmede içindekiler bölümlerin altındaki başlıkları da taşır.
            let chapters: Vec<&str> = b
                .toc
                .iter()
                .filter(|t| l != ChapterLayout::Auto || t.0 == 0)
                .map(|t| t.1.as_str())
                .collect();
            let shown: Vec<&str> = list.items.iter().map(|c| c.title.as_str()).collect();
            assert_eq!(shown, chapters, "{l:?}");
        }
    }
}

#[test]
fn the_preview_suggests_from_the_document() {
    // Belgede görünen başlık, belge bilgilerindekinden önce gelir.
    let p = docx_ebook_preview(&styled_book(), "dosya").unwrap();
    assert_eq!(p.title, "Kitabın & Adı");
    assert_eq!(p.author.as_deref(), Some("Çağla Yılmaz"));
    assert_eq!(p.language, "tr-TR");
    assert!(!p.own_cover && p.cover.is_none());

    let p = docx_ebook_preview(&pasted_story(), " hikâyem ").unwrap();
    assert_eq!((p.title.as_str(), p.author), ("hikâyem", None));
    assert_eq!(p.language, "und");
    assert!(p.own_cover && p.cover.as_deref() == Some(DOT));

    let with = |core: &str, text: &str| {
        let parts = [("docProps/core.xml", core.as_bytes().to_vec())];
        docx_ebook_preview(&docx(&para("", text), &[], &parts), "dosya").unwrap()
    };
    let core = |title: &str, author: &str| {
        format!("<c:p xmlns:c='c' xmlns:d='d'><d:title>{title}</d:title><d:creator>{author}</d:creator></c:p>")
    };
    let p = with(
        &core("Microsoft Word - Kayıp Şehir", "Ali Veli; python-docx;Ece"),
        "a",
    );
    assert_eq!(p.title, "Kayıp Şehir");
    assert_eq!(p.author.as_deref(), Some("Ali Veli, Ece"));
    // Programın yazdığı adlar ve bozuk belge bilgisi önerilmez.
    for c in [
        core("Word Document", "Windows Kullanıcısı"),
        "<bozuk".into(),
        core(" ", ""),
    ] {
        let p = with(&c, "a");
        assert_eq!((p.title.as_str(), p.author), ("dosya", None), "{c}");
    }
    // Şablonu İngilizce olan Türkçe yazı.
    let story = "Bir gün çok yağmur yağdı ve ben bu evde onu bekledim ama gelmedi. ".repeat(8);
    assert_eq!(with(&core("", ""), &story).language, "tr");

    // Eski programların ada kattığı yol ve uzantı: kişinin klasör adları kitabın adına girmesin.
    for (noted, want) in [
        (
            r"Microsoft Word - C:\Users\alice\Masaüstü\Kayıp Şehir.doc",
            "Kayıp Şehir",
        ),
        ("Microsoft Word - roman.DOCX", "roman"),
        (r"\\sunucu\ortak\Gece Treni.rtf", "Gece Treni"),
        ("Ya/Ya da: 1. kitap", "Ya/Ya da: 1. kitap"),
        ("St. Petersburg", "St. Petersburg"),
        (r"C:\", "dosya"),
    ] {
        assert_eq!(with(&core(noted, ""), "a").title, want, "{noted}");
    }
}

/// Word'ün "dil yok" yazışları dil değildir; bölge eki olan eski kodların kuyruğu atılır.
#[test]
fn odd_language_tags_do_not_reach_the_book() {
    let tagged = |tag: &str, text: &str| {
        let styles = format!(
            r#"<w:styles {NS}><w:docDefaults><w:rPrDefault><w:rPr><w:lang w:val="{tag}"/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#
        );
        docx(
            &para("", text),
            &[("s", "styles", "styles.xml")],
            &[("word/styles.xml", styles.into_bytes())],
        )
    };
    let story = "Bir gün çok yağmur yağdı ve ben bu evde onu bekledim ama gelmedi. ".repeat(8);
    for (tag, short) in [
        ("x-none", "und"),
        ("zxx", "und"),
        ("es-ES_tradnl", "es-ES"),
        ("tr\u{131}", "und"),
        ("hu-HU", "hu-HU"),
        // Word 2003'ün yazışı: yazı türü sonda.
        ("az-AZ-Latn", "az-Latn-AZ"),
        ("en-US-US", "en-US"),
        ("en-1", "en"),
    ] {
        let doc = tagged(tag, "yazı");
        assert_eq!(
            docx_ebook_preview(&doc, "x").unwrap().language,
            short,
            "{tag}"
        );
        assert_eq!(
            book(&doc, &options(ChapterLayout::Auto)).language,
            short,
            "{tag}"
        );
    }
    let p = docx_ebook_preview(&tagged("x-none", &story), "x").unwrap();
    assert_eq!(p.language, "tr");
}

#[test]
fn the_preview_refuses_what_the_conversion_refuses() {
    let err = |d: &[u8]| docx_ebook_preview(d, "x").unwrap_err();
    assert_eq!(err(&docx("<w:p/>", &[], &[])), OfficeError::Empty);
    assert_eq!(err(b"PK bozuk"), OfficeError::Decode);
    assert_eq!(
        err(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]),
        OfficeError::Encrypted
    );
}

#[test]
fn long_books_are_counted_whole_but_listed_in_part() {
    let body: String = (1..=620)
        .map(|i| para(r#"<w:outlineLvl w:val="0"/>"#, &format!("{i}. gün")) + &para("", "yazı"))
        .collect();
    let p = docx_ebook_preview(&docx(&body, &[], &[]), "x").unwrap();
    let list = &p.chapters[&ChapterLayout::Auto];
    assert_eq!((list.count, list.items.len()), (620, 500));
    assert_eq!(list.items[499].title, "500. gün");
}

/// Gövdesi Arapça belge: başlıklar ve paragraflar sağdan sola işaretli, dil etiketi şablondan kalma.
fn arabic_book() -> Vec<u8> {
    let right = "<w:bidi/>";
    let numbering = format!(
        r#"<w:numbering {NS}><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#
    );
    let note = r#"<w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#;
    let table = |pr: &str| {
        format!(
            r#"<w:tbl><w:tblPr>{pr}</w:tblPr><w:tblGrid><w:gridCol w:w="9"/><w:gridCol w:w="9"/></w:tblGrid><w:tr><w:tc>{}</w:tc><w:tc>{}</w:tc></w:tr></w:tbl>"#,
            para(right, "مدينة"),
            para("", "city")
        )
    };
    let body = [
        para(
            &format!(r#"{right}<w:outlineLvl w:val="0"/>"#),
            "الفصل الأول: النهاية!",
        ),
        para(
            right,
            "كان الليل طويلا والمدينة نائمة، وفي الشارع الضيق رجل يمشي.",
        ),
        para("", "The city was asleep."),
        para("", "***"),
        para(&format!(r#"{right}<w:jc w:val="right"/>"#), "في آخر السطر"),
        para(
            &format!(r#"{right}<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#),
            "أولا",
        ),
        table("<w:bidiVisual/>"),
        table("").replacen("</w:p></w:tc>", &format!("{note}</w:tc>"), 1),
    ]
    .concat();
    docx(
        &body,
        &[
            ("n", "numbering", "numbering.xml"),
            ("f", "footnotes", "footnotes.xml"),
        ],
        &[
            ("word/numbering.xml", numbering.into_bytes()),
            (
                "word/footnotes.xml",
                format!(
                    r#"<w:footnotes {NS}><w:footnote w:id="1">{}</w:footnote></w:footnotes>"#,
                    para("", "a city")
                )
                .into_bytes(),
            ),
        ],
    )
}

#[test]
fn a_book_written_right_to_left_also_turns_its_pages_that_way() {
    let doc = arabic_book();
    let mut opts = options(ChapterLayout::Auto);
    opts.language = Some("ar".into());
    opts.cover = Some(DOT.to_vec());
    let b = book(&doc, &opts);
    assert!(opf(&b).contains(r#"<spine toc="ncx" page-progression-direction="rtl">"#));
    for f in ["kapak.xhtml", "bolum-001.xhtml", "nav.xhtml"] {
        let t = String::from_utf8_lossy(&b.files[&format!("OEBPS/{f}")]).into_owned();
        assert!(t.contains(r#"xml:lang="ar" dir="rtl">"#), "{f}: {t}");
    }
    // İçindekilerin ve kapağın adı kitabın dilindedir.
    assert!(String::from_utf8_lossy(&b.files["OEBPS/nav.xhtml"]).contains("<h1>المحتويات</h1>"));
    assert!(page(&b, 0).contains("alt=\"الغلاف\""));

    let t = page(&b, 1);
    for want in [
        "<h1 id=\"h0\" dir=\"rtl\">الفصل",
        "<p dir=\"rtl\">كان",
        // İngilizce satır soldan sağa kalır, harfsiz satır kitaba uyar.
        "<p dir=\"ltr\">The city",
        "<p>***</p>",
        // Sağdan sola yazıda Word'ün "sağa yaslı"sı satır sonudur: sol.
        "<p class=\"e\" dir=\"rtl\">في آخر",
        // Listenin girintisi sağdadır.
        "<p class=\"m0\" dir=\"rtl\">1.",
        // Sütunları sağdan başlayan tablo ve soldan başlayan tablo.
        "<table dir=\"rtl\">\n<tr><td><p dir=\"rtl\">مدينة</p>\n</td><td><p dir=\"ltr\">city",
        "<table dir=\"ltr\">\n<tr><td><p dir=\"rtl\">مدينة<a",
        "</td><td><p>city",
        // Tablodaki not sayfanın sonundadır, yönü tablonunki değildir.
        "id=\"n1\"><p dir=\"ltr\"><a role=\"doc-backlink\" href=\"#r1\">1.</a> a city",
    ] {
        assert!(t.contains(want), "{want}\n{t}");
    }
    let css = String::from_utf8_lossy(&b.files["OEBPS/style.css"]).into_owned();
    assert!(
        css.contains(".e { text-align: left; }") && css.contains("p.m0 { margin-right: 1.4em; }")
    );

    same_with_one_click(&doc, "x");
    // Soldan sağa kitap bunları taşımaz.
    let latin = dump(
        &docx_to_epub(&styled_book(), "x", &options(ChapterLayout::Auto))
            .unwrap()
            .epub,
    );
    for no in [
        "page-progression",
        "margin-right",
        "xml:lang=\"tr-TR\" dir=",
    ] {
        assert!(!latin.contains(no), "{no}");
    }
}

/// Word'ün hazır madde imi Symbol yazı tipinin özel kodudur; telefonda yerinde boş kutu görünürdü.
#[test]
fn list_marks_are_characters_every_phone_has() {
    let level = |i: u8, font: &str, mark: char| {
        format!(
            r#"<w:lvl w:ilvl="{i}"><w:numFmt w:val="bullet"/><w:lvlText w:val="{mark}"/><w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}"/></w:rPr></w:lvl>"#
        )
    };
    let numbering = format!(
        r#"<w:numbering {NS}><w:abstractNum w:abstractNumId="1">{}{}{}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#,
        level(0, "Symbol", '\u{f0b7}'),
        level(1, "Wingdings", '\u{f0fc}'),
        level(2, "Courier New", 'o'),
    );
    let item = |l: u8, t: &str| {
        para(
            &format!(r#"<w:numPr><w:ilvl w:val="{l}"/><w:numId w:val="1"/></w:numPr>"#),
            t,
        )
    };
    let doc = docx(
        &[
            item(0, "elma"),
            item(1, "armut"),
            item(2, "ayva"),
            item(0, "Başlık").replace("</w:pPr>", r#"<w:outlineLvl w:val="0"/></w:pPr>"#),
            BREAK.into(),
            // Bu düzeyin imi "o" harfidir.
            item(2, "yeni sayfa"),
        ]
        .concat(),
        &[("n", "numbering", "numbering.xml")],
        &[("word/numbering.xml", numbering.into_bytes())],
    );
    let b = book(&doc, &options(ChapterLayout::Auto));
    let t = page(&b, 0);
    for want in ["•\u{a0}elma", "✓\u{a0}armut", "o\u{a0}ayva"] {
        assert!(t.contains(want), "{want}: {t}");
    }
    // Uzun web adresi sayfanın kenarından taşmaz, bölünür.
    let css = String::from_utf8_lossy(&b.files["OEBPS/style.css"]).into_owned();
    assert!(css.starts_with("body {") && css.contains("overflow-wrap: break-word; }"));
    // Madde imi başlıkta durur, bölümün adına girmez.
    assert!(page(&b, 1).contains(">• Başlık</h1>"));
    assert_eq!(names(&b), ["Başlık"]);
    let b = book(&doc, &options(ChapterLayout::PageBreaks));
    assert_eq!(names(&b), ["elma", "yeni sayfa"]);
    same_with_one_click(&doc, "x");
}

#[test]
fn web_links_are_written_as_valid_addresses() {
    let link = |id: &str, more: &str, t: &str| {
        format!(
            r#"<w:p><w:hyperlink r:id="{id}"{more}><w:r><w:t>{t}</w:t></w:r></w:hyperlink></w:p>"#
        )
    };
    let doc = docx(
        &[
            link("a", "", "tuhaf"),
            link("b", r#" w:anchor="B7""#, "bölümlü"),
            link("c", "", "sunucusuz"),
            link("d", "", "arapça"),
            link("e", "", "numaralı"),
        ]
        .concat(),
        &[
            (
                "a",
                "hyperlink",
                "https://example.com/a b?c=&lt;x&gt;&quot;y&quot;&amp;d=50%&amp;e=%C3%A7#bir#iki",
            ),
            ("b", "hyperlink", "https://example.com/makale/"),
            ("c", "hyperlink", "http:///"),
            ("d", "hyperlink", "https://ar.wikipedia.org/wiki/فرنسا"),
            ("e", "hyperlink", "http://ad:parola@[::1]:8080/a?b#c"),
        ],
        &[],
    );
    let b = book(&doc, &options(ChapterLayout::Auto));
    let t = page(&b, 0);
    for want in [
        "href=\"https://example.com/a%20b?c=%3Cx%3E%22y%22&amp;d=50%25&amp;e=%C3%A7#bir%23iki\">tuhaf",
        // Word adresin `#` sonrasını ayrı saklar.
        "href=\"https://example.com/makale/#B7\">bölümlü",
        "<p>sunucusuz</p>",
        "href=\"https://ar.wikipedia.org/wiki/فرنسا\">arapça",
        "href=\"http://ad:parola@[::1]:8080/a?b#c\">numaralı",
    ] {
        assert!(t.contains(want), "{want}: {t}");
    }
}

/// Hiçbir tarayıcının açamayacağı adres bağlantı olmaz, yazısı kalır.
#[test]
fn addresses_that_lead_nowhere_stay_text() {
    let one = |to: &str| {
        let doc = docx(
            r#"<w:p><w:hyperlink r:id="a"><w:r><w:t>bağ</w:t></w:r></w:hyperlink></w:p>"#,
            &[("a", "hyperlink", to)],
            &[],
        );
        page(&book(&doc, &options(ChapterLayout::Auto)), 0)
    };
    let long = format!("http://{}.com/", "a".repeat(64));
    for bad in [
        "http://ornek.com:99999/",
        "http://ornek.com:kapi/",
        "http://ornek.com:+80/",
        "http://[::1",
        "http://[1::2::3]/",
        "http://ornek..com/",
        "http://.com/",
        "http://ad@/",
        "http://a@b@ornek.com/",
        "http://a b@ornek.com/",
        "http://or\u{202e}nek.com/",
        "http:///yol",
        "mailto:",
        "mailto://",
        &long,
    ] {
        assert!(one(bad).contains("<p>bağ</p>"), "{bad}");
    }
    for (good, want) in [
        ("http://ornek.com.", "http://ornek.com."),
        ("https://türkçe.com:443/yol", "https://türkçe.com:443/yol"),
        ("https://हिन्दी.com/", "https://हिन्दी.com/"),
        ("mailto:ayse@example.com", "mailto:ayse@example.com"),
        // Android büyük harfli "HTTP:"yi açmaz.
        ("HTTP://ORNEK.com/Yol", "http://ORNEK.com/Yol"),
        ("Mailto:ayse@example.com", "mailto:ayse@example.com"),
    ] {
        assert!(
            one(good).contains(&format!("<a href=\"{want}\">bağ</a>")),
            "{good}"
        );
    }
}

/// Dipnot işareti de bir bağlantıdır. HTML'de bağlantının içinde bağlantı olmaz: dıştaki, içtekinin iki
/// yanında ayrı ayrı yazılır.
#[test]
fn links_never_sit_inside_each_other() {
    let run = |t: &str| format!(r#"<w:r><w:t xml:space="preserve">{t}</w:t></w:r>"#);
    let note = |i: u8| format!(r#"<w:r><w:footnoteReference w:id="{i}"/></w:r>"#);
    let web = |t: &str| format!(r#"<w:hyperlink r:id="w">{t}</w:hyperlink>"#);
    let near = |t: &str| format!(r#"<w:hyperlink w:anchor="y">{t}</w:hyperlink>"#);
    let line = |t: &str| format!("<w:p>{t}</w:p>");
    let ruby = format!(
        r#"<w:r><w:ruby><w:rt><w:r><w:t>oku</w:t></w:r></w:rt><w:rubyBase>{}</w:rubyBase></w:ruby></w:r>"#,
        near(&run("yaz"))
    );
    let body = [
        line(&web(&(run("kaynak") + &note(1) + &run(" devamı")))),
        line(&web(&note(2))),
        line(&web(&(run("dış ") + &near(&run("iç"))))),
        line(&web(&ruby)),
        line(&(r#"<w:bookmarkStart w:id="1" w:name="y"/>"#.to_owned() + &run("yer"))),
    ]
    .concat();
    let notes = format!(
        r#"<w:footnotes {NS}><w:footnote w:id="1">{}</w:footnote><w:footnote w:id="2">{}</w:footnote></w:footnotes>"#,
        para("", "bir"),
        para("", "iki")
    );
    let doc = docx(
        &body,
        &[
            ("w", "hyperlink", "https://example.com/"),
            ("f", "footnotes", "footnotes.xml"),
        ],
        &[("word/footnotes.xml", notes.into_bytes())],
    );
    let t = page(&book(&doc, &options(ChapterLayout::Auto)), 0);
    let mark = |k: u8| {
        format!("<a epub:type=\"noteref\" role=\"doc-noteref\" id=\"r{k}\" href=\"#n{k}\"><sup>{k}</sup></a>")
    };
    let web = "<a href=\"https://example.com/\">";
    for want in [
        format!("<p>{web}kaynak</a>{}{web} devamı</a></p>", mark(1)),
        format!("<p>{}</p>", mark(2)),
        format!("<p>{web}dış </a><a href=\"bolum-001.xhtml#b0\">iç</a></p>"),
        "<ruby><a href=\"bolum-001.xhtml#b0\">yaz</a><rt>oku</rt></ruby>".into(),
    ] {
        assert!(t.contains(&want), "{want}\n{t}");
    }
    same_with_one_click(&doc, "x");
}

/// Dipnotun geri dönüş numarası ilk paragrafının başındadır; tabloyla başlayan notta tablonun içine değil
/// önüne yazılır.
#[test]
fn a_note_may_start_with_a_table() {
    let cell = |t: &str| format!("<w:tc>{}</w:tc>", para("", t));
    let table = format!(
        r#"<w:tbl><w:tblGrid><w:gridCol w:w="9"/><w:gridCol w:w="9"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>"#,
        cell("x"),
        cell("y")
    );
    let notes = format!(
        r#"<w:footnotes {NS}><w:footnote w:id="1">{table}{}</w:footnote><w:footnote w:id="2">{}{table}</w:footnote></w:footnotes>"#,
        para("", "sonra"),
        para("", "önce")
    );
    let body = r#"<w:p><w:r><w:t>a</w:t><w:footnoteReference w:id="1"/></w:r><w:r><w:footnoteReference w:id="2"/></w:r></w:p>"#;
    let doc = docx(
        body,
        &[("f", "footnotes", "footnotes.xml")],
        &[("word/footnotes.xml", notes.into_bytes())],
    );
    let t = page(&book(&doc, &options(ChapterLayout::Auto)), 0);
    for want in [
        "id=\"n1\"><p><a role=\"doc-backlink\" href=\"#r1\">1.</a> </p><table>\n<tr><td><p>x</p>",
        "id=\"n2\"><p><a role=\"doc-backlink\" href=\"#r2\">2.</a> önce</p>\n<table>",
    ] {
        assert!(t.contains(want), "{want}\n{t}");
    }
    same_with_one_click(&doc, "x");
}

/// Siteden yapıştırılan yazıda boş görünen satırlar sıfır genişlikli karakter taşıyabilir: bunlardan ad ya
/// da bölüm olmaz.
#[test]
fn names_made_of_invisible_characters_are_empty() {
    let h = |l: u8, t: &str| para(&format!(r#"<w:outlineLvl w:val="{l}"/>"#), t);
    let body = [
        para(&style("Title"), "\u{200b}"),
        h(0, "\u{feff}\u{200b}"),
        h(1, "Bir"),
        para("", "yazı"),
        h(1, "\u{ad}\u{200f}"),
        para("", "yazı"),
        h(1, "\u{200b}İki"),
        para("", "yazı"),
    ]
    .concat();
    let core = "<c:p xmlns:c='c' xmlns:d='d'><d:title>\u{200b} \u{2060}</d:title><d:creator>\u{200b}</d:creator></c:p>";
    let doc = docx(
        &body,
        &[],
        &[("docProps/core.xml", core.as_bytes().to_vec())],
    );
    let p = docx_ebook_preview(&doc, "dosya").unwrap();
    assert_eq!((p.title.as_str(), p.author), ("dosya", None));
    for l in [
        ChapterLayout::Auto,
        ChapterLayout::TopHeading,
        ChapterLayout::EveryHeading,
    ] {
        let opts = EbookOptions {
            title: Some("\u{200b}".into()),
            author: Some("\u{200b}\u{feff}".into()),
            ..options(l)
        };
        let b = book(&doc, &opts);
        assert_eq!((b.title.as_str(), &b.author), ("dosya", &None));
        assert_eq!(names(&b), ["Bir", "\u{200b}İki"], "{l:?}");
        assert_eq!(p.chapters[&l].count, 2);
    }
}

/// Sütun en uzun sözcüğünden dar olamaz: telefona sığmayacak tablo küçük yazılır ve sözcükleri bölünebilir,
/// yoksa sağı sayfanın dışında kalırdı. Sığan tabloya dokunulmaz.
#[test]
fn tables_too_wide_for_a_phone_may_break_words() {
    let table = |rows: &[&[(&str, &str)]]| -> String {
        let row = |cells: &[(&str, &str)]| {
            let cell = |(span, text): &(&str, &str)| {
                format!(
                    r#"<w:tc><w:tcPr><w:gridSpan w:val="{span}"/></w:tcPr>{}</w:tc>"#,
                    para("", text)
                )
            };
            format!(
                "<w:tr>{}</w:tr>",
                cells.iter().map(cell).collect::<String>()
            )
        };
        format!(
            "<w:tbl>{}</w:tbl>",
            rows.iter().map(|r| row(r)).collect::<String>()
        )
    };
    let long = "sorumluluklarımız";
    let body = [
        table(&[&[("1", long), ("1", long), ("1", long)]]),
        // Uzun yazı değil uzun sözcük genişletir; birleşik hücreninki sütunlarına yayılır.
        table(&[
            &[("1", &"kısa söz ".repeat(30)), ("1", long)],
            &[("2", long)],
        ]),
        table(&[&[("1", "1"); 24]]),
    ]
    .concat();
    let doc = docx(&body, &[], &[]);
    let b = book(&doc, &options(ChapterLayout::Auto));
    let marks: Vec<bool> = page(&b, 0)
        .split("<table")
        .skip(1)
        .map(|t| t.starts_with(" class=\"w\""))
        .collect();
    assert_eq!(marks, [true, false, true]);
    let css = String::from_utf8_lossy(&b.files["OEBPS/style.css"]).into_owned();
    assert!(css.contains("table.w td, table.w th { overflow-wrap: anywhere;"));
    same_with_one_click(&doc, "x");
}

/// Tablodaki resmin payı sayfanın değil hücresinindir; sütunlar da Word'deki genişliklerini alır. Yoksa
/// telefonda pul kadar kalırdı.
#[test]
fn pictures_in_tables_keep_their_size() {
    let cell = |pr: &str, inner: &str| format!("<w:tc><w:tcPr>{pr}</w:tcPr>{inner}</w:tc>");
    // 150 punto: 139,2 punto yazı yeri.
    let (whole, half) = (picture("r", 1_767_840), picture("r", 883_920));
    let table = |grid: &str, rows: &str| {
        format!("<w:tbl><w:tblPr/><w:tblGrid>{grid}</w:tblGrid>{rows}</w:tbl>")
    };
    let row = |cells: &[String]| format!("<w:tr>{}</w:tr>", cells.concat());
    let grid = r#"<w:gridCol w:w="6000"/><w:gridCol w:w="3000"/>"#;
    let note = r#"<w:p><w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#;
    let inner = table(
        r#"<w:gridCol w:w="1500"/><w:gridCol w:w="1500"/>"#,
        &row(&[cell("", &half), cell("", &para("", "iç"))]),
    );
    let body = [
        whole.clone(),
        table(
            grid,
            &[
                row(&[cell("", &para("", "yazı")), cell("", &whole)]),
                row(&[cell("", &half), cell("", note)]),
                row(&[cell(r#"<w:gridSpan w:val="2"/>"#, &whole)]),
                row(&[cell("", &para("", "a")), cell("", &inner)]),
            ]
            .concat(),
        ),
        // Dar tablo telefonda sıkışmaz; sütunu eksik yazılmış tablodaki resim sayfaya göre kalır.
        table(
            r#"<w:gridCol w:w="1000"/>"#,
            &row(&[cell("", &half)]),
        ),
        table(
            r#"<w:gridCol w:w="6000"/>"#,
            &row(&[cell("", &whole), cell("", &whole)]),
        ),
        table(grid, &row(&[cell("", &para("", "resimsiz"))])),
        r#"<w:sectPr><w:pgSz w:w="11000" w:h="16838"/><w:pgMar w:left="1000" w:right="1000"/></w:sectPr>"#.into(),
    ]
    .concat();
    let notes =
        format!(r#"<w:footnotes {NS}><w:footnote w:id="1">{whole}</w:footnote></w:footnotes>"#);
    let doc = docx(
        &body,
        &[("r", "image", "media/r.png"), ("f", "footnotes", "n.xml")],
        &[
            ("word/media/r.png", DOT.to_vec()),
            ("word/n.xml", notes.into_bytes()),
            (
                "word/_rels/n.xml.rels",
                rels(&[("r", "image", "media/r.png")]),
            ),
        ],
    );
    // Tabloların, sütunların ve resimlerin genişlikleri, sırayla.
    let t = page(&book(&doc, &options(ChapterLayout::Auto)), 0);
    let shown = t.split('<').filter_map(|t| {
        let tag = t.split([' ', '>']).next()?;
        let width = t.split_once("width:").map_or("-", |w| w.1);
        ["table", "col", "img"]
            .contains(&tag)
            .then(|| format!("{tag} {}", width.split('%').next().unwrap()))
    });
    assert_eq!(
        shown.collect::<Vec<_>>().join(", "),
        "img 31, \
         table 100, col 67, col 33, img 100, img 24, img 32, \
         table 100, col 50, col 50, img 100, \
         table 60, col 100, img 100, \
         table -, img 31, img 31, \
         table -, \
         img 31"
    );
    same_with_one_click(&doc, "x");
}

/// Denetimin kendisi: bozulmuş kitabı geçirmemeli.
#[test]
fn the_checker_notices_broken_books() {
    let opts = EbookOptions {
        cover: Some(DOT.to_vec()),
        ..options(ChapterLayout::Auto)
    };
    let good = docx_to_epub(&styled_book(), "x", &opts).unwrap().epub;
    check(&good).unwrap();
    for (file, from, to, why) in [
        ("bolum-002", "id=\"n1\"", "id=\"n9\"", "#n1 hedefi yok"),
        ("bolum-002", "</table>", "", "bolum-002"),
        (
            "bolum-002",
            "<h3 id=\"h2\">",
            "<h3 id=\"h1\">",
            "kimliği iki kez",
        ),
        ("bolum-003", "img/i0.png", "img/i7.png", "img/i7.png yok"),
        ("bolum-002", ".com/?a", ".com/? a", "adres geçersiz"),
        (
            "bolum-002",
            "<strong>",
            "<strong><p>a</p>",
            "<strong> içinde <p>",
        ),
        (
            "content.opf",
            "href=\"style.css\"",
            "href=\"stil.css\"",
            "stil.css listede var",
        ),
        (
            "content.opf",
            "content=\"cover-image\"",
            "content=\"css\"",
            "kapak bildirimi",
        ),
        (
            "content.opf",
            "<itemref idref=\"c1\"/>",
            "",
            "okuma sırasında olmayan",
        ),
        (
            "nav.xhtml",
            "2. Gelişme",
            "Başka",
            "içindekiler listesi ayrı",
        ),
    ] {
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        for e in unpack(&good) {
            let how = if e.stored {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            };
            z.start_file(
                e.name.as_str(),
                SimpleFileOptions::default().compression_method(how),
            )
            .unwrap();
            let mut data = e.data;
            if e.name.contains(file) {
                let t = String::from_utf8(data).unwrap();
                assert!(t.contains(from), "{file}: {from}");
                data = t.replacen(from, to, 1).into_bytes();
            }
            z.write_all(&data).unwrap();
        }
        let e = check(&z.finish().unwrap().into_inner()).unwrap_err();
        assert!(e.contains(why), "{why}: {e}");
    }
}

#[test]
fn every_heading_also_means_bare_numbers_and_repeated_titles() {
    let every = |body: &str| {
        let b = book(&docx(body, &[], &[]), &options(ChapterLayout::EveryHeading));
        (
            b.toc.into_iter().map(|t| t.1).collect::<Vec<_>>(),
            b.pages.len(),
        )
    };
    let story = |marks: &[&str]| -> String {
        marks
            .iter()
            .map(|m| para("", m) + &para("", "yazı"))
            .collect()
    };
    // Sırayla giden numaralar bölümdür; aradaki başka sayılar değildir.
    let (toc, pages) = every(&story(&["1", "2.", "1987", "\u{200b}- 3 -", "4)", "7"]));
    assert_eq!(
        (toc, pages),
        (
            ["1", "2.", "\u{200b}- 3 -", "4)"].map(String::from).into(),
            4
        )
    );
    assert_eq!(every(&story(&["I", "II", "III."])).0, ["I", "II", "III."]);
    assert_eq!(every(&story(&["1", "5"])).0, ["Ad"]);
    // Öteki biçimler sayıları bölüm saymaz, yazıyla sayılmış bölüm adını tanır.
    let doc = docx(&story(&["1", "2", "Altıncı Bölüm"]), &[], &[]);
    for layout in [ChapterLayout::Auto, ChapterLayout::TopHeading] {
        assert_eq!(names(&book(&doc, &options(layout))), ["Altıncı Bölüm"]);
    }

    // "Konu Başlığı" bir kez kullanıldıysa kitabın adı, sık kullanıldıysa bölüm adıdır.
    let titled = |names: &[&str]| -> String {
        names
            .iter()
            .map(|m| para(&style("Title"), m) + &para("", "yazı"))
            .collect()
    };
    assert_eq!(every(&titled(&["Kitap"])).0, ["Ad"]);
    assert_eq!(every(&titled(&["Kitap", "Kaçış"])).0, ["Kaçış"]);
    assert_eq!(every(&titled(&["\u{200b}", "Kitap", "Kaçış"])).0, ["Kaçış"]);
    assert_eq!(
        every(&titled(&["Kaçış", "Yol", "Dönüş"])).0,
        ["Kaçış", "Yol", "Dönüş"]
    );
    assert_eq!(
        every(&titled(&["Bölüm 1", "Bölüm 2"])).0,
        ["Bölüm 1", "Bölüm 2"]
    );
}

/// Sonu yazılmamış alan kitabın kalanını gizlemez; Symbol tipindeki harf bir kez çevrilir.
#[test]
fn a_broken_field_and_symbol_letters_in_a_book() {
    let sign = r#"<w:p><w:r><w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol"/></w:rPr><w:t>s</w:t><w:sym w:font="Symbol" w:char="F0B8"/></w:r></w:p>"#;
    let body = [
        r#"<w:p><w:r><w:t xml:space="preserve">bir </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>REF x</w:instrText></w:r><w:r><w:t>iki</w:t></w:r></w:p>"#.to_owned(),
        sign.to_owned(),
        para("", "son"),
    ]
    .concat();
    let b = book(&docx(&body, &[], &[]), &options(ChapterLayout::Auto));
    let text = page(&b, 0);
    for t in ["bir iki", "σ÷", "son"] {
        assert!(text.contains(t), "{t}: {text}");
    }
}
