//! E-kitap ayarlarının işçi süreçteki yolu: gerçek uygulama ikilisi `--pf-worker` ile başlatılır.

use std::cell::RefCell;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use pathfinder_lib::worker::{run_with, Job, Outcome, Reply, FLAG};
use pf_convert::{ChapterLayout, EbookOptions};

/// İşçi. Geçici dosya defteri gerçek veri dizinine yazılmasın diye kendi dizini verilir.
fn worker(data: &Path, hook: Option<&str>) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_pathfinder"));
    c.arg(FLAG).env("PF_DATA_DIR", data);
    c.env_remove("PF_WORKER_TEST");
    if let Some(h) = hook {
        c.env("PF_WORKER_TEST", h);
    }
    c
}

fn story() -> Vec<u8> {
    let body: String = ["Bölüm 1", "Şehir uyuyordu.", "Bölüm 2", "Son."]
        .iter()
        .map(|t| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>"))
        .chain(["<w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>gizli</w:t></w:r></w:p>".into()])
        .collect();
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    for (n, t) in [
        ("_rels/.rels", r#"<Relationships><Relationship Id="a" Type="x/officeDocument" Target="word/document.xml"/></Relationships>"#.to_owned()),
        ("word/document.xml", format!(r#"<w:document xmlns:w="w"><w:body>{body}</w:body></w:document>"#)),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

struct Place {
    root: tempfile::TempDir,
}

impl Place {
    fn new() -> Self {
        let p = Place {
            root: tempfile::tempdir().unwrap(),
        };
        for d in ["veri", "belge", "cikti"] {
            fs::create_dir(p.root.path().join(d)).unwrap();
        }
        fs::write(p.at("belge/hikaye.docx"), story()).unwrap();
        image::RgbImage::from_pixel(30, 48, image::Rgb([10, 60, 90]))
            .save(p.at("belge/kapak.png"))
            .unwrap();
        p
    }

    fn at(&self, name: &str) -> std::path::PathBuf {
        self.root.path().join(name)
    }

    fn names(&self, dir: &str) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(self.at(dir))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        v.sort();
        v
    }

    fn run(&self, job: &Job) -> Result<Reply, String> {
        run_with(
            worker(&self.at("veri"), None),
            job,
            &AtomicBool::new(false),
            &|_| {},
            Duration::from_secs(60),
        )
    }

    fn book(&self) -> Job {
        Job::Ebook {
            src: self.at("belge/hikaye.docx"),
            out_dir: Some(self.at("cikti")),
            options: EbookOptions {
                title: Some("Işık & Gölge".into()),
                author: Some("Ayşe Öz".into()),
                language: Some("tr".into()),
                cover: Some(self.at("belge/kapak.png")),
                chapters: ChapterLayout::EveryHeading,
            },
        }
    }
}

#[test]
fn a_book_with_settings_is_made_in_the_worker() {
    let p = Place::new();
    let seen = RefCell::new(vec![]);
    let r = run_with(
        worker(&p.at("veri"), None),
        &p.book(),
        &AtomicBool::new(false),
        &|x| seen.borrow_mut().push(x),
        Duration::from_secs(60),
    );
    let made = p.at("cikti/hikaye.epub");
    assert_eq!(
        r,
        Ok(Reply::Converted(Outcome {
            files: vec![made.clone()],
            dir: None,
            notes: vec!["hiddenContent".into()]
        }))
    );
    assert_eq!(seen.borrow().last(), Some(&1.0));
    let mut z = zip::ZipArchive::new(fs::File::open(&made).unwrap()).unwrap();
    let mut opf = String::new();
    z.by_name("OEBPS/content.opf")
        .unwrap()
        .read_to_string(&mut opf)
        .unwrap();
    for want in [
        "<dc:title>Işık &amp; Gölge</dc:title><dc:creator>Ayşe Öz</dc:creator>",
        "properties=\"cover-image\"",
    ] {
        assert!(opf.contains(want), "{want}: {opf}");
    }
    // Kaynağın yanına hiçbir şey yazılmaz.
    assert_eq!(p.names("belge"), ["hikaye.docx", "kapak.png"]);
    assert_eq!(fs::read(p.at("belge/hikaye.docx")).unwrap(), story());
}

#[test]
fn the_settings_window_is_filled_by_the_worker() {
    let p = Place::new();
    let r = p.run(&Job::EbookPreview {
        src: p.at("belge/hikaye.docx"),
    });
    let Ok(Reply::EbookPreview(v)) = r else {
        panic!("{r:?}");
    };
    assert_eq!((v.title.as_str(), v.own_cover), ("hikaye", false));
    let titles: Vec<&str> = v.chapters[&ChapterLayout::Auto]
        .items
        .iter()
        .map(|c| c.title.as_str())
        .collect();
    assert_eq!(titles, ["Bölüm 1", "Bölüm 2"]);

    let r = p.run(&Job::EbookCover {
        src: p.at("belge/kapak.png"),
    });
    let Ok(Reply::EbookCover(c)) = r else {
        panic!("{r:?}");
    };
    assert_eq!((c.width, c.height), (30, 48));

    // Resim olmayan kapak ve belge olmayan dosya.
    let r = p.run(&Job::EbookCover {
        src: p.at("belge/hikaye.docx"),
    });
    assert_eq!(r, Err("cover".into()));
    let r = p.run(&Job::EbookPreview {
        src: p.at("belge/kapak.png"),
    });
    assert_eq!(r, Err("unsupported".into()));
    assert_eq!(p.names("belge"), ["hikaye.docx", "kapak.png"]);
}

#[test]
fn a_stuck_book_can_be_cancelled_and_leaves_nothing() {
    let p = Place::new();
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let r = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            cancel.store(true, Ordering::Relaxed);
        });
        run_with(
            worker(&p.at("veri"), Some("hang")),
            &p.book(),
            &cancel,
            &|_| {},
            Duration::from_secs(60),
        )
    });
    assert_eq!(r, Err("cancelled".into()));
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(p.names("cikti").is_empty());
}

#[test]
fn jobs_keep_their_shape() {
    let json = |j: &Job| serde_json::to_value(j).unwrap();
    assert_eq!(
        json(&Job::EbookPreview {
            src: "/a.docx".into()
        }),
        serde_json::json!({"op": "ebook_preview", "src": "/a.docx"})
    );
    // Arayüzün gönderdiği ayarlar eksik alanla da okunur.
    let j: Job = serde_json::from_str(
        r#"{"op":"ebook","src":"/a.docx","options":{"title":"A","chapters":"pageBreaks"}}"#,
    )
    .unwrap();
    let Job::Ebook { options, .. } = &j else {
        panic!("{j:?}");
    };
    assert_eq!(options.title.as_deref(), Some("A"));
    assert_eq!(options.chapters, ChapterLayout::PageBreaks);
    assert_eq!((&options.author, &options.cover), (&None, &None));
}
