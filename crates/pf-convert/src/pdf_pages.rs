//! PDF sayfa aracı: birleştirme, bölme, döndürme, silme, sıralama.
//!
//! İş, kaynak PDF'lerin ve istenen sayfaların listesidir ([`assemble`]). Sayfalar resme çevrilmez:
//! metin, yazı tipleri, bağlantılar, form alanları ve yorumlar nesne nesne taşınır (`lopdf`);
//! yalnızca alınan sayfalardan ulaşılan nesneler yazılır, ortak olanlar bir kez.
//!
//! Belgenin geneline ait parçalar alınan sayfalara göre yeniden kurulur: yer imleri ve belge içi
//! bağlantılar (gösterdikleri sayfa kaldıysa), form alanları (aynı adlılar ayrılarak), katmanlar,
//! etiketler, sayfa numaraları, ekli dosyalar. Artık doğru olmayan iddialar taşınmaz: dijital imza
//! düşer (sayfadaki görüntüsü damga olarak kalır), PDF/A ve PDF/UA işareti silinir. Kullanıcının
//! bilmesi gerekenler [`Output::notes`] ile bildirilir.
//!
//! Belge bilgileri (yazar, tarih, üretici, XMP, gömülü fotoğrafların EXIF'i) varsayılanda taşınmaz
//! ([`Options::keep_metadata`]).

mod annots;
mod build;
mod copy;
mod form;
mod labels;
mod layers;
mod link;
mod outline;
mod resources;
mod source;
mod table;
mod tags;
mod thumb;

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{self, BufWriter, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use hayro::hayro_syntax::Pdf;
use lopdf::{Document, Object, SaveOptions};
use pf_core::Format;
use serde::{Deserialize, Serialize};

use crate::write::{self, PagesDir, TempFile};
use crate::{Control, ConvertError, Options, Output};
use build::{Builder, Slot};
use source::Source;

pub use thumb::thumbnails;

/// Bir işte en çok kaynak ve sayfa.
const MAX_SOURCES: usize = 2_000;
const MAX_PAGES: usize = 100_000;
const STACK: usize = 16 << 20;
/// lopdf nesne konumlarını 32 bitle yazar: daha büyük dosyada tablo bozulurdu.
const MAX_OUTPUT: u64 = 4_000_000_000;

/// Çıktının bir sayfası.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRef {
    /// Kaynak listesindeki sıra (0'dan).
    pub source: usize,
    /// Kaynaktaki sayfa (0'dan).
    pub page: usize,
    /// Sayfanın kendi dönüşüne eklenecek açı, saat yönünde; 90'ın katı.
    #[serde(default)]
    pub rotate: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Bütün sayfalar tek PDF'e.
    Single,
    /// Her sayfa kendi PDF'ine, bir klasöre.
    Each,
}

/// Belge hakkında, düzenleyicinin bilmesi gerekenler.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Info {
    pub pages: Vec<PageInfo>,
    /// Dijital imzası var: kaydedilen dosyada geçerli olmaz.
    pub signed: bool,
    /// Okunan içeriğin özeti; [`assemble`] dosyanın hâlâ aynı olduğunu bununla anlar.
    pub stamp: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageInfo {
    /// Göründüğü boyut (punto; sayfanın kendi dönüşü uygulanmış).
    pub width: f32,
    pub height: f32,
    /// [`thumbnails`]'a verilecek sıra; sayfa çizilemiyorsa `None`.
    pub thumb: Option<u32>,
}

/// Çıktıda olmayan ya da değişen, kullanıcının bilmesi gereken şeyler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Note {
    Signature,
    Attachments,
    FormScripts,
    Conformance,
    Tags,
    Damaged,
}

impl Note {
    fn code(self) -> &'static str {
        match self {
            Note::Signature => "signature",
            Note::Attachments => "attachments",
            Note::FormScripts => "formScripts",
            Note::Conformance => "conformance",
            Note::Tags => "tags",
            Note::Damaged => "damaged",
        }
    }
}

/// Belgenin sayfa sayısı, sayfa boyutları ve imzalı olup olmadığı.
pub fn info(src: &Path) -> Result<Info, ConvertError> {
    guard(|| {
        let data = source::read(src)?;
        let stamp = source::stamp(&data);
        let doc = crate::compress::pdf::doc::open(&data)?;
        let leaves = source::leaves(&doc)?;
        if leaves.len() > MAX_PAGES {
            return Err(ConvertError::TooLarge);
        }
        let signed = form::Form::read(&doc).any_signed(&doc);
        drop(doc);
        // Küçük resimleri başka bir okuyucu çizer: sayfalar nesne numarasıyla eşlenir.
        let pdf = Pdf::new(data).ok();
        let drawn: HashMap<(u32, i32), u32> = pdf
            .iter()
            .flat_map(|p| p.pages().iter().zip(0u32..))
            .filter_map(|(p, i)| {
                let id = p.raw().obj_id()?;
                Some(((id.obj_number, id.gen_number), i))
            })
            .collect();
        let pages = leaves
            .iter()
            .map(|l| {
                let thumb =
                    l.id.and_then(|id| drawn.get(&(id.0, i32::from(id.1))).copied());
                let size = thumb
                    .zip(pdf.as_ref())
                    .and_then(|(i, p)| p.pages().get(i as usize))
                    .map(|p| p.render_dimensions());
                let (width, height) = size.unwrap_or((595.0, 842.0));
                PageInfo {
                    width,
                    height,
                    thumb,
                }
            })
            .collect();
        Ok(Info {
            pages,
            signed,
            stamp,
        })
    })
}

/// `pages`'teki sayfaları sırasıyla yazar. Çıktı ilk kaynağın adını alır ve (`Options::out_dir`
/// yoksa) onun yanına yazılır; var olan dosyanın üzerine yazılmaz, kaynaklar değişmez.
///
/// `Each`te PDF → resim gibi klasör açılır (`rapor/rapor-01.pdf` …); tek sayfa istenmişse tek dosya
/// yazılır.
///
/// `stamps`: kaynakların, `pages` hazırlanırkenki [`Info::stamp`]'leri. İçeriği o zamandan beri değişen
/// dosyada sayfa numaraları başka sayfaları gösterir: iş [`ConvertError::Changed`] ile durur. Boş liste:
/// bilinmiyor, bakılmaz.
pub fn assemble(
    sources: &[PathBuf],
    stamps: &[String],
    pages: &[PageRef],
    mode: Mode,
    opts: &Options,
    ctl: &Control<'_>,
) -> Result<Output, ConvertError> {
    let out = guard(|| assemble_inner(sources, stamps, pages, mode, opts, ctl))?;
    let used: Vec<&Path> = (0..sources.len())
        .filter(|&i| pages.iter().any(|p| p.source == i))
        .map(|i| sources[i].as_path())
        .collect();
    write::settle_shared_permissions(&used, &out.files, out.dir.as_deref());
    Ok(out)
}

/// Okuyuculardan birinin bozuk dosyada panik etmesi "bozuk dosya" hatasıdır. İç içe yapılar (etiketler,
/// yer imleri) özyinelemeyle gezilir; Windows'ta ana iş parçacığının yığını 1 MB'tır, iş bu yüzden
/// kendi yığınıyla çalışır.
fn guard<T: Send>(
    work: impl FnOnce() -> Result<T, ConvertError> + Send,
) -> Result<T, ConvertError> {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(s, work)
            .ok()
            .and_then(|t| t.join().ok())
            .unwrap_or(Err(ConvertError::Decode))
    })
}

fn assemble_inner(
    sources: &[PathBuf],
    stamps: &[String],
    pages: &[PageRef],
    mode: Mode,
    opts: &Options,
    ctl: &Control<'_>,
) -> Result<Output, ConvertError> {
    if sources.len() > MAX_SOURCES || pages.len() > MAX_PAGES {
        return Err(ConvertError::TooLarge);
    }
    let known = |p: &PageRef| p.source < sources.len() && p.rotate % 90 == 0;
    let paired = stamps.is_empty() || stamps.len() == sources.len();
    if pages.is_empty() || !pages.iter().all(known) || !paired {
        return Err(ConvertError::Unsupported);
    }
    let first = sources[0].as_path();
    let dir = match &opts.out_dir {
        Some(d) => d.as_path(),
        None => first.parent().ok_or(ConvertError::Write)?,
    };
    let stem = first.file_stem().ok_or(ConvertError::Write)?;
    ctl.check()?;
    (ctl.progress)(0.02);
    let work = Work {
        sources,
        stamps,
        pages,
        keep_metadata: opts.keep_metadata,
        dir,
        stem,
        ctl,
    };
    match mode {
        Mode::Each if pages.len() > 1 => work.each(),
        _ => work.single(),
    }
}

struct Work<'a> {
    sources: &'a [PathBuf],
    stamps: &'a [String],
    pages: &'a [PageRef],
    keep_metadata: bool,
    dir: &'a Path,
    stem: &'a OsStr,
    ctl: &'a Control<'a>,
}

impl Work<'_> {
    /// Kaynakları sırayla açar; her birinden istenen sayfalarla `take`'i çağırır. Bellekte bir anda tek
    /// kaynak bulunur.
    fn each_source(
        &self,
        mut take: impl FnMut(&mut Source, &[Slot]) -> Result<(), ConvertError>,
    ) -> Result<(), ConvertError> {
        for (i, path) in self.sources.iter().enumerate() {
            let slots: Vec<Slot> = self
                .pages
                .iter()
                .enumerate()
                .filter(|(_, p)| p.source == i)
                .map(|(at, p)| Slot {
                    at,
                    page: p.page,
                    turn: p.rotate,
                })
                .collect();
            if slots.is_empty() {
                continue;
            }
            self.ctl.check()?;
            let mut src = Source::open(path)?;
            // Dosya, düzenleyici açıkken değişmiş olabilir.
            let same = self.stamps.get(i).is_none_or(|s| *s == src.stamp);
            if !same || slots.iter().any(|s| s.page >= src.pages.len()) {
                return Err(ConvertError::Changed);
            }
            take(&mut src, &slots)?;
        }
        Ok(())
    }

    fn single(&self) -> Result<Output, ConvertError> {
        let total = self.pages.len();
        let solo = self.pages.iter().all(|p| p.source == self.pages[0].source);
        let mut out = Builder::new(total, solo, self.keep_metadata);
        let mut done = 0;
        self.each_source(|src, slots| {
            out.add(src, slots, true)?;
            // Yazılamayacak kadar büyüyen iş, belleği doldurmadan durur.
            if out.bytes > MAX_OUTPUT {
                return Err(ConvertError::TooLarge);
            }
            done += slots.len();
            (self.ctl.progress)(0.05 + 0.6 * done as f32 / total as f32);
            Ok(())
        })?;
        self.ctl.check()?;
        let (doc, notes) = out.finish();
        let tmp = TempFile::create(self.dir)?;
        save(doc, tmp.path(), self.ctl)?;
        let mut data = std::fs::read(tmp.path()).map_err(|_| ConvertError::Encode)?;
        if let Some(at) = table::pack(&mut data) {
            rewrite(tmp.path(), at as u64, &data[at..])
                .map_err(|e| ConvertError::from_write(&e))?;
        }
        verify(data, total)?;
        self.ctl.check()?;
        let file = tmp.commit(self.dir, self.stem, Format::Pdf)?;
        (self.ctl.progress)(1.0);
        Ok(Output {
            files: vec![file],
            dir: None,
            notes,
        })
    }

    fn each(&self) -> Result<Output, ConvertError> {
        let total = self.pages.len();
        let mut dir = PagesDir::create(self.dir, self.stem, total, Format::Pdf)?;
        (self.ctl.dir_created)(dir.path());
        let mut notes: Vec<&'static str> = Vec::new();
        let mut done = 0;
        self.each_source(|src, slots| {
            for s in slots {
                self.ctl.check()?;
                let mut out = Builder::new(1, true, self.keep_metadata);
                out.add(src, &[Slot { at: 0, ..*s }], false)?;
                let (mut doc, own) = out.finish();
                for n in own {
                    if !notes.contains(&n) {
                        notes.push(n);
                    }
                }
                let mut bytes = Vec::new();
                doc.save_with_options(&mut bytes, options())
                    .map_err(|_| ConvertError::Encode)?;
                table::pack(&mut bytes);
                dir.add(s.at + 1, &bytes)?;
                verify(bytes, 1)?;
                done += 1;
                (self.ctl.progress)(0.05 + 0.93 * done as f32 / total as f32);
            }
            Ok(())
        })?;
        self.ctl.check()?;
        let (dir, mut files) = dir.finish();
        // Sayfalar kaynak kaynak yazıldı; adlardaki numara çıktı sırasıdır.
        files.sort();
        (self.ctl.progress)(1.0);
        Ok(Output {
            files,
            dir: Some(dir),
            notes,
        })
    }
}

fn options() -> SaveOptions {
    SaveOptions::builder()
        .use_object_streams(true)
        .use_xref_streams(true)
        .compression_level(6)
        .build()
}

fn save(mut doc: Document, path: &Path, ctl: &Control<'_>) -> Result<(), ConvertError> {
    let size: u64 = doc
        .objects
        .values()
        .map(|o| match o {
            Object::Stream(s) => s.content.len() as u64 + 128,
            _ => 128,
        })
        .sum();
    if size > MAX_OUTPUT {
        return Err(ConvertError::TooLarge);
    }
    let file = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| ConvertError::from_write(&e))?;
    let mut to = Meter {
        file: BufWriter::with_capacity(1 << 20, file),
        done: 0,
        total: size.max(1),
        told: Instant::now(),
        ctl,
    };
    let saved = doc
        .save_with_options(&mut to, options())
        .and_then(|()| to.file.flush())
        .and_then(|()| to.file.get_ref().sync_all());
    ctl.check()?;
    saved.map_err(|e| ConvertError::from_write(&e))
}

/// Dosyanın `at`'tan sonrasını değiştirir.
fn rewrite(path: &Path, at: u64, tail: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).open(path)?;
    file.set_len(at)?;
    file.seek(io::SeekFrom::Start(at))?;
    file.write_all(tail)?;
    file.sync_all()
}

/// Yazarken ilerlemeyi bildirir (yavaş bellekte uzun sürebilir; sessizlik donma sayılır) ve iptali
/// dinler.
struct Meter<'a> {
    file: BufWriter<std::fs::File>,
    done: u64,
    total: u64,
    told: Instant,
    ctl: &'a Control<'a>,
}

impl Write for Meter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Büyük akışlar parça parça geçer.
        let n = self.file.write(&buf[..buf.len().min(4 << 20)])?;
        self.done += n as u64;
        if self.told.elapsed() > Duration::from_millis(200) {
            self.told = Instant::now();
            if self.ctl.cancel.load(Ordering::Relaxed) {
                return Err(io::Error::other("cancelled"));
            }
            let part = (self.done as f64 / self.total as f64).min(1.0) as f32;
            (self.ctl.progress)(0.65 + 0.3 * part);
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Yazılan belge bağımsız bir okuyucuyla açılıyor ve bütün sayfalarını gösteriyor mu.
fn verify(data: Vec<u8>, pages: usize) -> Result<(), ConvertError> {
    match Pdf::new(data) {
        Ok(p) if p.pages().len() == pages => Ok(()),
        _ => Err(ConvertError::Encode),
    }
}
