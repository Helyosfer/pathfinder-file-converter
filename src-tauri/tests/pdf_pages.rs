//! PDF sayfa aracının işleri gerçek işçi süreçte: sayfa listesi, küçük resimler, kayıt.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pathfinder_lib::worker::{run_with, run_with_events, Job, Outcome, Reply, FLAG};
use pdf_writer::{Content, Pdf, Rect, Ref};
use pf_convert::pdf_pages::{Mode, PageRef};

const LONG: Duration = Duration::from_secs(30);

/// Gerçek veri dizinine dokunmayan işçi; `hook`: hata ayıklama derlemesindeki donma taklidi.
fn cmd(data: &Path, hook: Option<&str>) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_pathfinder"));
    c.arg(FLAG);
    c.env("PF_DATA_DIR", data);
    c.env_remove("PF_WORKER_TEST");
    if let Some(h) = hook {
        c.env("PF_WORKER_TEST", h);
    }
    c
}

fn pdf(path: &Path, pages: usize) -> PathBuf {
    let mut pdf = Pdf::new();
    let (catalog, tree) = (Ref::new(1), Ref::new(2));
    let ids: Vec<Ref> = (0..pages).map(|i| Ref::new(10 + 2 * i as i32)).collect();
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree)
        .kids(ids.iter().copied())
        .count(pages as i32);
    for id in &ids {
        let content = Ref::new(id.get() + 1);
        let mut page = pdf.page(*id);
        page.media_box(Rect::new(0.0, 0.0, 200.0, 100.0));
        page.parent(tree);
        page.contents(content);
        drop(page);
        let mut c = Content::new();
        c.rect(0.0, 0.0, 50.0, 50.0);
        c.fill_nonzero();
        pdf.stream(content, &c.finish());
    }
    fs::write(path, pdf.finish()).unwrap();
    path.to_path_buf()
}

fn all(source: usize, pages: usize) -> Vec<PageRef> {
    (0..pages)
        .map(|page| PageRef {
            source,
            page,
            rotate: 0,
        })
        .collect()
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn reads_the_pages_and_draws_them_one_by_one() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("veri");
    let src = pdf(&d.path().join("a.pdf"), 9);
    let go = AtomicBool::new(false);
    let r = run_with(
        cmd(&data, None),
        &Job::PdfInfo { src: src.clone() },
        &go,
        &|_| {},
        LONG,
    );
    let Ok(Reply::PdfInfo(i)) = r else {
        panic!("{r:?}")
    };
    assert_eq!((i.pages.len(), i.signed), (9, false));
    assert_eq!((i.pages[8].width, i.pages[8].thumb), (200.0, Some(8)));

    let job = |pages: Vec<u32>| Job::PdfThumbs {
        src: src.clone(),
        pages,
        side: 120,
    };
    let mut got = vec![];
    let r = run_with_events(
        cmd(&data, None),
        &job(vec![7, 0, 3, 99]),
        &go,
        &|_| {},
        LONG,
        |_| {},
        |n, jpeg| got.push((n, jpeg)),
    );
    assert_eq!(r, Ok(Reply::Drawn));
    got.sort();
    // Olmayan sayfa ötekileri durdurmaz, çizilemedi diye bildirilir.
    let shape: Vec<(u32, bool)> = got.iter().map(|(n, j)| (*n, j.is_some())).collect();
    assert_eq!(shape, [(0, true), (3, true), (7, true), (99, false)]);
    // Base64 JPEG: `FF D8 FF` her zaman `/9j/` ile başlar; dört baytın katı uzunlukta.
    let jpeg = got[0].1.as_ref().unwrap();
    assert!(jpeg.starts_with("/9j/") && jpeg.len() % 4 == 0, "{jpeg}");

    // İptal: kalan sayfalar beklenmez.
    let stop = AtomicBool::new(false);
    let r = run_with_events(
        cmd(&data, None),
        &job((0..9).cycle().take(5000).collect()),
        &stop,
        &|_| {},
        LONG,
        |_| {},
        |_, _| stop.store(true, Ordering::Relaxed),
    );
    assert_eq!(r, Err("cancelled".to_string()));
}

#[test]
fn saves_one_file_or_one_per_page() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("veri");
    let (a, b) = (
        pdf(&d.path().join("rapor.pdf"), 2),
        pdf(&d.path().join("ek.pdf"), 1),
    );
    let out = d.path().join("cikti");
    fs::create_dir(&out).unwrap();
    let mut pages = all(0, 2);
    pages.extend(all(1, 1));
    let job = |mode| Job::PdfPages {
        sources: vec![a.clone(), b.clone()],
        stamps: vec![],
        pages: pages.clone(),
        mode,
        out_dir: Some(out.clone()),
        keep_metadata: false,
    };
    let go = AtomicBool::new(false);
    let seen = std::cell::RefCell::new(vec![]);
    let r = run_with(
        cmd(&data, None),
        &job(Mode::Single),
        &go,
        &|p| seen.borrow_mut().push(p),
        LONG,
    );
    let single = Outcome {
        files: vec![out.join("rapor.pdf")],
        dir: None,
        notes: vec![],
    };
    assert_eq!(r, Ok(Reply::Converted(single)));
    assert_eq!(seen.borrow().last(), Some(&1.0));
    assert!(
        seen.borrow().is_sorted(),
        "ilerleme geri gitmez: {:?}",
        seen.borrow()
    );
    let r = run_with(cmd(&data, None), &job(Mode::Each), &go, &|_| {}, LONG);
    let Ok(Reply::Converted(o)) = r else {
        panic!("{r:?}")
    };
    assert_eq!(o.dir, Some(out.join("rapor")));
    assert_eq!(
        names(&out.join("rapor")),
        ["rapor-01.pdf", "rapor-02.pdf", "rapor-03.pdf"]
    );
    // İş bitince defter kalmaz.
    assert_eq!(names(&data.join("gecici")), [""; 0]);
}

/// Her sayfadan sonra ilerleme bildiren iş hiç sessiz kalmaz; iptal yine de hemen durdurur.
#[test]
fn splitting_hundreds_of_small_pages_can_be_cancelled() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("veri");
    let src = pdf(&d.path().join("a.pdf"), 8);
    let job = Job::PdfPages {
        sources: vec![src],
        stamps: vec![],
        pages: all(0, 8).into_iter().cycle().take(4000).collect(),
        mode: Mode::Each,
        out_dir: None,
        keep_metadata: false,
    };
    let (stop, after) = (AtomicBool::new(false), std::cell::Cell::new(0));
    let progress = |p: f32| {
        if p > 0.06 {
            stop.store(true, Ordering::Relaxed);
            after.set(after.get() + 1);
        }
    };
    let r = run_with(cmd(&data, None), &job, &stop, &progress, LONG);
    assert_eq!(r.err().as_deref(), Some("cancelled"));
    assert_eq!(after.get(), 1);
    assert_eq!(names(d.path()), ["a.pdf", "veri"]);
}

/// İşin ortasında donan işçi öldürülür; yarım dosya, yarım klasör ve geçici dosya kalmaz.
#[test]
fn a_hung_save_is_stopped_and_cleaned_up() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("veri");
    let src = pdf(&d.path().join("a.pdf"), 6);
    for mode in [Mode::Single, Mode::Each] {
        let job = Job::PdfPages {
            sources: vec![src.clone()],
            stamps: vec![],
            pages: all(0, 6),
            mode,
            out_dir: None,
            keep_metadata: false,
        };
        let r = run_with(
            cmd(&data, Some("hang_midway")),
            &job,
            &AtomicBool::new(false),
            &|_| {},
            Duration::from_millis(800),
        );
        assert_eq!(r, Err("timeout".to_string()));
        assert_eq!(names(d.path()), ["a.pdf", "veri"], "{mode:?}");
    }
}

#[test]
fn failures_come_back_as_codes() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("veri");
    let bad = d.path().join("bozuk.pdf");
    fs::write(&bad, b"%PDF-1.7\nbozuk").unwrap();
    let go = AtomicBool::new(false);
    let run = |job: &Job| run_with(cmd(&data, None), job, &go, &|_| {}, LONG);
    assert_eq!(
        run(&Job::PdfInfo { src: bad.clone() }),
        Err("decode".into())
    );
    let gone = Job::PdfInfo {
        src: d.path().join("yok.pdf"),
    };
    assert_eq!(run(&gone), Err("notFound".into()));
    let job = Job::PdfPages {
        sources: vec![bad],
        stamps: vec![],
        pages: all(0, 1),
        mode: Mode::Single,
        out_dir: None,
        keep_metadata: false,
    };
    assert_eq!(run(&job), Err("decode".into()));
    assert_eq!(names(d.path()), ["bozuk.pdf", "veri"]);
}

/// Düzenleyici açıkken değişen dosyadan, sayfa numaraları kaydığı için, silinen sayfa kaydedilirdi.
#[test]
fn a_file_that_changed_under_the_editor_is_not_saved() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("veri");
    let src = pdf(&d.path().join("a.pdf"), 3);
    let go = AtomicBool::new(false);
    let run = |job: &Job| run_with(cmd(&data, None), job, &go, &|_| {}, LONG);
    let Ok(Reply::PdfInfo(seen)) = run(&Job::PdfInfo { src: src.clone() }) else {
        panic!("sayfalar okunamadı")
    };
    let job = Job::PdfPages {
        sources: vec![src.clone()],
        stamps: vec![seen.stamp],
        pages: all(0, 2),
        mode: Mode::Single,
        out_dir: None,
        keep_metadata: false,
    };
    pdf(&src, 4);
    assert_eq!(run(&job), Err("changed".into()));
    assert_eq!(names(d.path()), ["a.pdf", "veri"]);
    pdf(&src, 3);
    assert!(run(&job).is_ok());
}

#[test]
fn jobs_are_written_with_snake_case_names() {
    let job = Job::PdfPages {
        sources: vec!["/a.pdf".into()],
        stamps: vec!["ab".into()],
        pages: vec![PageRef {
            source: 0,
            page: 3,
            rotate: 90,
        }],
        mode: Mode::Each,
        out_dir: None,
        keep_metadata: false,
    };
    assert_eq!(
        serde_json::to_string(&job).unwrap(),
        r#"{"op":"pdf_pages","sources":["/a.pdf"],"stamps":["ab"],"pages":[{"source":0,"page":3,"rotate":90}],"mode":"each","out_dir":null}"#
    );
}
