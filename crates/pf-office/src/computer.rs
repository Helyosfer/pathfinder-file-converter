//! Bilgisayardaki yazı tipleri. Yalnız bizimkilerin hiçbirinde olmayan harfler (Çince, Japonca,
//! Korece, Hintçe, emoji…) için bakılır; öteki her şey her bilgisayarda aynı çizilir.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, MutexGuard, OnceLock};

use fontdb::{Database, FaceInfo, Style, ID};
use typst::foundations::Bytes;
use typst::text::Font;

/// Bir belge için alınan en çok yazı tipi ailesi; belgenin adını verdikleri ayrıca sayılır.
const MAX_FAMILIES: usize = 8;
/// Bir belge için en çok bu kadar kez aranır.
const MAX_TRIES: usize = 200;
/// Bundan büyük yazı tipi dosyası okunmaz.
const MAX_FILE: usize = 80 * 1024 * 1024;
/// Hangi yazı tipinin yeteceğine bir kerede bu kadar harfle bakılır.
const SAMPLE: usize = 400;

/// Dile göre sırayla denenen aileler: Windows'un, macOS'un ve Linux dağıtımlarının kendi yazı tipleri.
const JAPANESE: &[&str] = &[
    "Yu Gothic",
    "Meiryo",
    "MS PGothic",
    "Hiragino Sans",
    "Noto Sans CJK JP",
    "Noto Sans JP",
    "IPAPGothic",
    "TakaoPGothic",
];
const KOREAN: &[&str] = &[
    "Malgun Gothic",
    "Apple SD Gothic Neo",
    "Noto Sans CJK KR",
    "Noto Sans KR",
    "NanumGothic",
];
const CHINESE: &[&str] = &[
    "Microsoft YaHei",
    "SimSun",
    "PingFang SC",
    "Noto Sans CJK SC",
    "Noto Sans SC",
    "WenQuanYi Micro Hei",
    "WenQuanYi Zen Hei",
    "Microsoft JhengHei",
];

/// Renkli emoji çizenler; harf sayısına bakılsaydı emojisi nokta nokta olan bir yazı tipi seçilebilirdi.
const EMOJI: &[&str] = &[
    "Segoe UI Emoji",
    "Apple Color Emoji",
    "Noto Color Emoji",
    "Twemoji",
];

/// Harflerin dilinin bilinen yazı tipleri, sonra emojininkiler.
fn known(letters: &BTreeSet<char>) -> impl Iterator<Item = &'static str> {
    let any = |from: char, to: char| letters.range(from..=to).next().is_some();
    let emoji = any('\u{1f000}', '\u{1faff}') || any('\u{2600}', '\u{27bf}');
    let own: &[&str] = if any('\u{3041}', '\u{30ff}') {
        JAPANESE
    } else if any('\u{ac00}', '\u{d7a3}') {
        KOREAN
    } else if any('\u{2e80}', '\u{9fff}') || any('\u{f900}', '\u{faff}') {
        CHINESE
    } else {
        &[]
    };
    own.iter()
        .chain(EMOJI.iter().filter(move |_| emoji))
        .copied()
}

#[derive(Default)]
pub(crate) struct Computer {
    all: OnceLock<Database>,
    /// Açılmış yazı tipleri; `None`: kullanılamıyor.
    open: Mutex<HashMap<ID, Option<Font>>>,
    /// Hiçbirinde bulunmayan harfler; bir daha aranmaz.
    absent: Mutex<BTreeSet<char>>,
}

/// Bir belge için alınanlar.
#[derive(Default)]
pub(crate) struct Taken {
    /// Denenecekleri sırayla; ailenin kalını düzünün ardındadır.
    pub fonts: Vec<Font>,
    /// Belgede geçen ad ve ailesi.
    pub names: Vec<(String, String)>,
}

impl Computer {
    fn all(&self) -> &Database {
        self.all.get_or_init(|| {
            let mut db = Database::new();
            db.load_system_fonts();
            db
        })
    }

    /// `missing` harflerini çizecek yazı tipleri: önce dilin bilinen yazı tipleri, sonra en çok harfi
    /// olanlar; belgenin adını verdikleri (`named`) bilgisayarda varsa onlar da.
    pub fn draw(&self, missing: &BTreeSet<char>, named: &BTreeSet<&str>) -> Taken {
        let mut absent = self.absent.lock().unwrap_or_else(|e| e.into_inner());
        let mut left: Vec<char> = missing.difference(&absent).copied().collect();
        if left.is_empty() {
            return Taken::default();
        }
        let draws = |f: &Font, c: &char| f.info().coverage.contains(*c as u32);
        let mut ids: Vec<ID> = vec![];
        let mut from_known = known(missing).filter_map(|n| self.find(n));
        for _ in 0..MAX_TRIES {
            if left.is_empty() || ids.len() == MAX_FAMILIES {
                break;
            }
            let n = left.len().min(SAMPLE);
            let listed = from_known.next();
            let Some(id) = listed.or_else(|| self.widest(&left[..n])) else {
                // Hiçbir yazı tipinde yok.
                absent.extend(left.drain(..n));
                continue;
            };
            let before = left.len();
            if let Some(f) = self.open(id) {
                left.retain(|c| !draws(&f, c));
            }
            if left.len() < before {
                ids.push(id);
            } else if listed.is_none() {
                // İşe yaramayan bir daha önerilmez.
                self.lock().insert(id, None);
            }
        }
        let mut names = vec![];
        for name in named {
            let Some(id) = self.find(name) else { continue };
            let font = self.open(id);
            let Some(f) = font.filter(|f| missing.iter().any(|c| draws(f, c))) else {
                continue;
            };
            if !ids.contains(&id) {
                if ids.len() >= 2 * MAX_FAMILIES {
                    continue;
                }
                ids.push(id);
            }
            names.push(((*name).to_owned(), f.info().family.clone()));
        }
        let fonts = ids
            .iter()
            .flat_map(|id| [Some(*id), self.bold_of(*id)])
            .filter_map(|id| self.open(id?))
            .collect();
        Taken { fonts, names }
    }

    /// Ailenin düz yazı tipi; ad hangi dilde yazılmışsa o adla bulunur.
    fn find(&self, name: &str) -> Option<ID> {
        let name = name.trim().to_lowercase();
        let same = |f: &&FaceInfo| f.families.iter().any(|n| n.0.to_lowercase() == name);
        self.all()
            .faces()
            .filter(|f| f.style == Style::Normal)
            .filter(same)
            .min_by_key(|f| f.weight.0.abs_diff(400))
            .map(|f| f.id)
    }

    fn bold_of(&self, id: ID) -> Option<ID> {
        let own = self.all().face(id)?;
        let family = &own.families.first()?.0;
        self.all()
            .faces()
            .filter(|f| f.style == Style::Normal && f.weight.0 >= 600)
            .filter(|f| f.families.iter().any(|n| n.0 == *family))
            .min_by_key(|f| f.weight.0.abs_diff(700))
            .map(|f| f.id)
    }

    /// `letters`in en çoğunu çizen yazı tipi; açılamadığı bilinenler sayılmaz.
    fn widest(&self, letters: &[char]) -> Option<ID> {
        let open = self.lock();
        self.all()
            .faces()
            .filter(|f| f.style == Style::Normal && !matches!(open.get(&f.id), Some(None)))
            .filter_map(|f| {
                let family = f.families.first()?.0.as_str();
                // Harfin yerine yalnız kutu çizer.
                if family.starts_with("Last") && family.ends_with("Resort") {
                    return None;
                }
                let count = self.all().with_face_data(f.id, |data, index| {
                    let face = ttf_parser::Face::parse(data, index).ok()?;
                    let has = |c: &&char| face.glyph_index(**c).is_some();
                    Some(letters.iter().filter(has).count())
                })??;
                let odd = f.weight.0.abs_diff(400) + u16::from(f.monospaced) * 50;
                (count > 0).then_some((count, Reverse(odd), f.id))
            })
            .max_by_key(|f| (f.0, f.1))
            .map(|f| f.2)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<ID, Option<Font>>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn open(&self, id: ID) -> Option<Font> {
        self.lock()
            .entry(id)
            .or_insert_with(|| {
                let data = self.all().with_face_data(id, |data, index| {
                    let face = ttf_parser::Face::parse(data, index).ok()?;
                    // Gömülmesine izin verilmeyen ve yalnız nokta resimlerinden oluşan yazı tipi alınmaz.
                    let allowed = face.permissions() != Some(ttf_parser::Permissions::Restricted);
                    let t = face.tables();
                    let drawn = t.glyf.is_some()
                        || t.cff.is_some()
                        || t.cff2.is_some()
                        || t.colr.is_some()
                        || t.svg.is_some()
                        || t.sbix.is_some()
                        || t.cbdt.is_some();
                    let usable = allowed && drawn && data.len() <= MAX_FILE;
                    usable.then(|| (data.to_vec(), index))
                })??;
                let font = Font::new(Bytes::new(data.0), data.1)?;
                crate::typeset::embeds(&font).then_some(font)
            })
            .clone()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::borrow::Cow;
    use std::sync::Arc;

    use super::*;
    use crate::glyph::{assemble, names, set, table, u16_at};
    use crate::typeset::{layout, Fonts, Images};
    use typst::layout::FrameItem;

    const CALADEA: &[u8] = include_bytes!("../fonts/Caladea-Regular.ttf");

    /// Yalnız verilen yazı tiplerinin kurulu olduğu bilgisayar.
    pub fn having(fonts: Vec<Vec<u8>>) -> Arc<Computer> {
        let mut db = Database::new();
        fonts.into_iter().for_each(|f| db.load_font_data(f));
        let out = Computer::default();
        out.all.set(db).unwrap();
        Arc::new(out)
    }

    /// `letters`i bir em genişliğinde çizen yazı tipi. `change` tablolarını değiştirebilir.
    pub fn font(name: &str, letters: &str, change: impl Fn(&[u8; 4], &mut Vec<u8>)) -> Vec<u8> {
        let get = |tag: &[u8; 4]| table(CALADEA, tag).unwrap().to_vec();
        let any = ttf_parser::Face::parse(CALADEA, 0).unwrap();
        let shape = usize::from(any.glyph_index('H').unwrap().0);
        let mut map: Vec<(u32, usize)> = letters.chars().map(|c| (c as u32, shape)).collect();
        map.sort_unstable();
        let mut wide = u16_at(&get(b"head"), 18).unwrap().to_be_bytes().to_vec();
        wide.resize(2 + 2 * usize::from(any.number_of_glyphs()), 0);
        let mut hhea = get(b"hhea");
        set(&mut hhea, 34, 1);
        let mut tables = vec![
            (*b"cmap", crate::lookalike::cmap(&map)),
            (*b"name", names(name, false, false, "")),
            (*b"hmtx", wide),
            (*b"hhea", hhea),
        ];
        tables.extend([b"head", b"maxp", b"loca", b"glyf", b"OS/2", b"post"].map(|t| (*t, get(t))));
        for (tag, t) in &mut tables {
            change(tag, t);
        }
        tables.retain(|t| !t.1.is_empty());
        assemble([0, 1, 0, 0], tables)
    }

    fn plain(name: &str, letters: &str) -> Vec<u8> {
        font(name, letters, |_, _| {})
    }

    fn own() -> Fonts {
        Fonts::from_data([CALADEA.to_vec()])
    }

    fn ask(fonts: &Fonts, text: &'static str, named: &[&'static str]) -> Option<Fonts> {
        fonts.completed(std::iter::once(Cow::Borrowed(text)), named.iter().copied())
    }

    #[test]
    fn letters_are_borrowed_only_when_missing() {
        let shelf = [("Az", "中"), ("Cok", "中文字"), ("Adli", "文")];
        let fonts = own().beside(having(shelf.map(|(n, l)| plain(n, l)).to_vec()));
        assert!(ask(&fonts, "abc ğüş “—”", &["Adli"]).is_none());
        let got = ask(&fonts, "a中文", &["ADLI", "Yok"]).unwrap();
        let list = |wanted| got.borrowed(wanted).collect::<Vec<_>>();
        assert_eq!(list(None), ["Cok", "Adli"]);
        assert_eq!(list(Some("adli")), ["Adli", "Cok"]);
        assert!(got.covers('字') && !got.covers('漢'));
        // Bilgisayarda da olmayan harf ikinci kez aranmaz.
        assert!(ask(&got, "漢", &[]).is_none());
        assert!(got_absent(&fonts).contains(&'漢'));
    }

    /// Aynı emojiyi çizenlerden bilineni alınır; dilin yazı tipleri yine öndedir.
    #[test]
    fn emoji_come_from_the_emoji_font() {
        let shelf = [
            ("Az Bilinen", "🐛🐞"),
            ("Noto Color Emoji", "🐛"),
            ("SimSun", "中"),
        ];
        let fonts = own().beside(having(shelf.map(|(n, l)| plain(n, l)).to_vec()));
        let got = ask(&fonts, "中🐛", &[]).unwrap();
        assert_eq!(
            got.borrowed(None).collect::<Vec<_>>(),
            ["SimSun", "Noto Color Emoji"]
        );
    }

    fn got_absent(fonts: &Fonts) -> BTreeSet<char> {
        fonts.computer().unwrap().absent.lock().unwrap().clone()
    }

    #[test]
    fn the_fonts_of_the_computer_are_read_only_when_needed() {
        let pc = Arc::new(Computer::default());
        let fonts = own().beside(pc.clone());
        assert!(ask(&fonts, "abc", &["Arial"]).is_none());
        assert!(pc.all.get().is_none());
    }

    #[test]
    fn fonts_that_cannot_be_put_in_a_pdf_are_passed_over() {
        // Çizgisiz: yalnız nokta resimleri olan yazı tipi böyledir.
        let empty = font("Bozuk", "中文", |tag, t| {
            if matches!(tag, b"glyf" | b"loca") {
                t.clear();
            }
        });
        // OS/2'deki izin alanı: gömülemez.
        let closed = font("Yasak", "中文", |tag, t| {
            if tag == b"OS/2" {
                set(t, 8, 2);
            }
        });
        let fonts = own().beside(having(vec![empty, closed, plain("Iyi", "中")]));
        let got = ask(&fonts, "中文", &["Bozuk", "Yasak"]).unwrap();
        assert_eq!(got.borrowed(None).collect::<Vec<_>>(), ["Iyi"]);
        assert!(!got.covers('文'));
    }

    /// Word ve Excel dosyaları da aynı yerden geçer.
    #[test]
    fn every_document_gets_the_missing_letters() {
        let fonts = own().beside(having(vec![plain("Deneme Han", "中")]));
        let page = layout(
            "#set text(font: \"Caladea\")\na中".into(),
            &fonts,
            &Images::new(),
        );
        let doc = page.unwrap();
        let mut used = vec![];
        let mut open = vec![&doc.pages()[0].frame];
        while let Some(f) = open.pop() {
            for (_, item) in f.items() {
                match item {
                    FrameItem::Group(g) => open.push(&g.frame),
                    FrameItem::Text(t) => used.push(t.font.info().family.clone()),
                    _ => {}
                }
            }
        }
        assert_eq!(used, ["Caladea", "Deneme Han"]);
    }
}
