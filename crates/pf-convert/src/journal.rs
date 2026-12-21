//! Geçici dosya kayıt defteri: çökme ya da elektrik kesintisinden sonra arkada kalan
//! `.pathfinder-<pid>-<n>.tmp` dosyalarını güvenle temizlemek için.
//!
//! Her işçi süreci veri dizinindeki `gecici/` altında kendine ait bir defter açar ve süreç
//! yaşadığı sürece onun üzerinde **özel kilit** tutar. Bir geçici dosya oluşturulmadan önce yolu
//! deftere yazılır ve diske işlenir (`P` satırı); oluşturulunca aygıt ve inode numarası eklenir
//! (`I` satırı). İş normal biterse defter silinir.
//!
//! Temizleyici (`sweep`) yalnızca kilidi alınabilen, yani sahibi ölmüş defterleri işler. Süreç
//! çökünce, öldürülünce ya da makine kapanınca kilit kendiliğinden düşer; PID başka bir sürece
//! geçse bile canlı süreç kendi defterinin kilidini tuttuğu için yanılma olmaz. Bir dosya ancak
//! hepsi birden sağlanırsa silinir:
//! - defterde kayıtlı;
//! - adı tam olarak `.pathfinder-<defter sahibinin pid'i>-<sayı>.tmp`;
//! - sembolik bağ ya da klasör değil, sıradan bir dosya;
//! - (Unix) sahibi bu kullanıcı ve kaydedilen aygıt/inode tutuyor; inode kaydedilemeden çökülmüşse
//!   dosya defterden sonra oluşturulmuş olmalı;
//! - aynı PID'li canlı bir defter yok.
//!
//! Deftere girmemiş hiçbir dosyaya, başka uygulamaların ya da kullanıcının dosyalarına ve
//! süren dönüşümlerin dosyalarına dokunulmaz. Klasörler asla silinmez.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const HEADER: &str = "pathfinder-gecici 1";
const EXT: &str = "kayit";
/// `P` satırıyla dosyanın oluşturulması arasındaki saat farkına pay (sn).
const CLOCK_SLACK: u64 = 2;

struct Open {
    file: File,
    path: PathBuf,
}

static JOURNAL: Mutex<Option<Open>> = Mutex::new(None);

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Bu süreç için defter açar. Defter açılamazsa geçici dosyalar yine oluşturulur, yalnızca
/// çökme sonrası temizlik için kaydedilmez (eski davranış).
pub fn init(dir: &Path) -> io::Result<()> {
    let mut slot = JOURNAL.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_some() {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    let pid = std::process::id();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    // Önce gizli adla açılıp kilitlenir, sonra `.kayit` adına taşınır: temizleyici defteri
    // kilitsiz bir an bile görmez (kilit dosyanın kendisinde, ad değişince korunur).
    let hidden = dir.join(format!(".acilis-{pid}-{stamp}"));
    let path = dir.join(format!("{pid}-{stamp}.{EXT}"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&hidden)?;
    if let Err(e) = file.try_lock() {
        let _ = fs::remove_file(&hidden);
        return Err(io::Error::other(e.to_string()));
    }
    writeln!(file, "{HEADER}\t{pid}\t{}", now_secs())?;
    file.sync_all()?;
    fs::rename(&hidden, &path)?;
    sync_dir(dir);
    *slot = Some(Open { file, path });
    Ok(())
}

/// Defter açıksa bir satır ekler ve diske işler.
fn append(line: &str) {
    let mut slot = JOURNAL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(j) = slot.as_mut() {
        let _ = j
            .file
            .write_all(line.as_bytes())
            .and_then(|()| j.file.sync_data());
    }
}

/// Geçici dosya oluşturulmadan hemen önce.
pub(crate) fn intent(path: &Path) {
    if let Some(enc) = encode(path) {
        append(&format!("P\t{enc}\n"));
    }
}

/// Niyeti yazılan ad oluşturulamadı (ad başkasına ait ya da yazma hatası): kayıt geri alınır.
pub(crate) fn not_ours(path: &Path) {
    if let Some(enc) = encode(path) {
        append(&format!("X\t{enc}\n"));
    }
}

/// Geçici dosya oluşturulduktan hemen sonra: kimliği (aygıt, inode) kaydedilir.
pub(crate) fn created(path: &Path) {
    let Some(enc) = encode(path) else { return };
    #[cfg(unix)]
    if let Ok(m) = fs::symlink_metadata(path) {
        use std::os::unix::fs::MetadataExt;
        append(&format!("I\t{}\t{}\t{enc}\n", m.dev(), m.ino()));
    }
    #[cfg(not(unix))]
    let _ = enc;
}

/// İş normal bittiğinde: defter silinir (kalan geçici dosya yoktur; `TempFile` kendini siler).
pub fn finish() {
    let mut slot = JOURNAL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(j) = slot.take() {
        let _ = fs::remove_file(&j.path);
        if let Some(d) = j.path.parent() {
            sync_dir(d);
        }
        drop(j.file);
    }
}

// Yollar satır sonu ve sekme içerebilir: baytları onaltılık yazılır.
#[cfg(unix)]
fn encode(p: &Path) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;
    Some(
        p.as_os_str()
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}
#[cfg(not(unix))]
fn encode(p: &Path) -> Option<String> {
    p.to_str()
        .map(|s| s.bytes().map(|b| format!("{b:02x}")).collect())
}

fn decode(s: &str) -> Option<PathBuf> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect();
    let bytes = bytes?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
    }
    #[cfg(not(unix))]
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

/// Temizliğin sonucu (testler ve günlük için).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sweep {
    /// Silinen geçici dosyalar.
    pub removed: Vec<PathBuf>,
    /// Sahibi yaşayan (kilitli) defter sayısı: dokunulmadı.
    pub live: usize,
    /// İşlenip silinen ölü defter sayısı.
    pub journals: usize,
    /// Defterde olup koşulları sağlamadığı için bırakılan yollar.
    pub kept: Vec<PathBuf>,
}

struct Entry {
    pid: u32,
    started: u64,
    intents: Vec<PathBuf>,
    ids: HashMap<PathBuf, (u64, u64)>,
}

fn parse(file: &File) -> Option<Entry> {
    let mut lines = BufReader::new(file).lines();
    let head = lines.next()?.ok()?;
    let mut h = head.split('\t');
    if h.next()? != HEADER {
        return None;
    }
    let pid = h.next()?.parse().ok()?;
    let started = h.next()?.parse().ok()?;
    let mut e = Entry {
        pid,
        started,
        intents: Vec::new(),
        ids: HashMap::new(),
    };
    let mut not_ours = HashSet::new();
    for line in lines {
        // Elektrik kesintisinde son satır yarım kalabilir: okunamayan satır atlanır.
        let Ok(line) = line else { break };
        let f: Vec<&str> = line.split('\t').collect();
        match f.as_slice() {
            ["P", p] => {
                if let Some(p) = decode(p) {
                    e.intents.push(p);
                }
            }
            ["X", p] => {
                if let Some(p) = decode(p) {
                    not_ours.insert(p);
                }
            }
            ["I", dev, ino, p] => {
                if let (Ok(d), Ok(i), Some(p)) = (dev.parse(), ino.parse(), decode(p)) {
                    e.ids.insert(p, (d, i));
                }
            }
            _ => {}
        }
    }
    // Oluşturulamayan adlar adaydan çıkar (kimliği kaydedilmiş, yani gerçekten bizim olanlar kalır).
    e.intents
        .retain(|p| !not_ours.contains(p) || e.ids.contains_key(p));
    Some(e)
}

fn name_matches(p: &Path, pid: u32) -> bool {
    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some(rest) = name.strip_prefix(&format!(".pathfinder-{pid}-")) else {
        return false;
    };
    let Some(n) = rest.strip_suffix(".tmp") else {
        return false;
    };
    !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
}

/// Bir yolun silinmesi güvenli mi (bkz. modül belgesi).
fn safe_to_remove(p: &Path, e: &Entry) -> bool {
    if !p.is_absolute() || !name_matches(p, e.pid) {
        return false;
    }
    let Ok(m) = fs::symlink_metadata(p) else {
        return false;
    };
    if !m.file_type().is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid her zaman başarılıdır, yan etkisi yoktur.
        if m.uid() != unsafe { libc::geteuid() } {
            return false;
        }
        match e.ids.get(p) {
            Some(&(dev, ino)) => {
                if m.dev() != dev || m.ino() != ino {
                    return false;
                }
            }
            None => {
                // Kimlik yazılamadan çökülmüş: dosya en azından defterden sonra oluşmuş olmalı.
                if (m.mtime().max(0) as u64) + CLOCK_SLACK < e.started {
                    return false;
                }
            }
        }
    }
    #[cfg(not(unix))]
    let _ = m;
    true
}

/// `dir` altındaki sahibi ölmüş defterleri işler; güvenli olan geçici dosyaları siler.
pub fn sweep(dir: &Path) -> Sweep {
    let mut out = Sweep::default();
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    let mut dead: Vec<(PathBuf, File)> = Vec::new();
    let mut live_pids: HashSet<u32> = HashSet::new();
    for ent in rd.flatten() {
        let path = ent.path();
        if path.extension().and_then(|x| x.to_str()) != Some(EXT) {
            continue;
        }
        let Ok(ft) = ent.file_type() else { continue };
        if !ft.is_file() {
            continue;
        }
        let Ok(file) = OpenOptions::new().read(true).write(true).open(&path) else {
            continue;
        };
        match file.try_lock() {
            Ok(()) => dead.push((path, file)),
            Err(_) => {
                out.live += 1;
                if let Some(pid) = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.split('-').next())
                    .and_then(|s| s.parse().ok())
                {
                    live_pids.insert(pid);
                }
            }
        }
    }
    for (path, file) in dead {
        let Some(e) = parse(&file) else {
            // Tanınmayan biçim: kendi dosyamız olmayabilir, dokunulmaz.
            continue;
        };
        let mut seen = HashSet::new();
        let candidates = e
            .intents
            .iter()
            .chain(e.ids.keys())
            .filter(|p| seen.insert(p.to_path_buf()));
        for p in candidates {
            if live_pids.contains(&e.pid) || !safe_to_remove(p, &e) {
                if fs::symlink_metadata(p).is_ok() {
                    out.kept.push(p.clone());
                }
                continue;
            }
            if fs::remove_file(p).is_ok() {
                out.removed.push(p.clone());
            }
        }
        // Defter, kilidi tutulurken silinir: aynı anda çalışan ikinci bir temizleyici onu
        // ya hiç bulamaz ya da kilitli görüp atlar.
        if !live_pids.contains(&e.pid) && fs::remove_file(&path).is_ok() {
            out.journals += 1;
        }
        drop(file);
    }
    sync_dir(dir);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal(dir: &Path, pid: u32, started: u64, lines: &[String]) -> PathBuf {
        let p = dir.join(format!("{pid}-1.{EXT}"));
        let mut s = format!("{HEADER}\t{pid}\t{started}\n");
        for l in lines {
            s.push_str(l);
            s.push('\n');
        }
        fs::write(&p, s).unwrap();
        p
    }

    #[cfg(unix)]
    fn id_line(p: &Path) -> String {
        use std::os::unix::fs::MetadataExt;
        let m = fs::metadata(p).unwrap();
        format!("I\t{}\t{}\t{}", m.dev(), m.ino(), encode(p).unwrap())
    }

    fn p_line(p: &Path) -> String {
        format!("P\t{}", encode(p).unwrap())
    }

    #[test]
    fn paths_survive_the_round_trip() {
        let p = Path::new("/tmp/a b\tc\nd/ğüş/.pathfinder-12-3.tmp");
        assert_eq!(decode(&encode(p).unwrap()).unwrap(), p);
        assert_eq!(decode("zz"), None);
        assert_eq!(decode("abc"), None);
    }

    #[test]
    fn only_exact_temp_names_of_the_owner_match() {
        assert!(name_matches(Path::new("/x/.pathfinder-41-0.tmp"), 41));
        assert!(name_matches(Path::new("/x/.pathfinder-41-17.tmp"), 41));
        assert!(!name_matches(Path::new("/x/.pathfinder-410-0.tmp"), 41));
        assert!(!name_matches(Path::new("/x/.pathfinder-41-.tmp"), 41));
        assert!(!name_matches(Path::new("/x/.pathfinder-41-0.tmp.jpg"), 41));
        assert!(!name_matches(Path::new("/x/.pathfinder-41-a.tmp"), 41));
        assert!(!name_matches(Path::new("/x/foto.jpg"), 41));
    }

    #[cfg(unix)]
    #[test]
    fn dead_journal_removes_only_its_own_recorded_temp_files() {
        let data = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let o = out.path();
        let pid = 4_000_001;
        // Defterde kayıtlı ve kimliği tutan geçici dosya: silinir.
        let tmp = o.join(format!(".pathfinder-{pid}-0.tmp"));
        fs::write(&tmp, b"yarim").unwrap();
        // Defterde yalnızca niyeti olan (kimlik yazılamadan çökülmüş) dosya: silinir.
        let tmp2 = o.join(format!(".pathfinder-{pid}-1.tmp"));
        fs::write(&tmp2, b"yarim").unwrap();
        // Kullanıcının dosyası defterde kayıtlı olsa bile: dokunulmaz.
        let user = o.join("foto.jpg");
        fs::write(&user, b"kullanici").unwrap();
        // Adı uyan ama deftere girmemiş dosya: dokunulmaz.
        let unlisted = o.join(format!(".pathfinder-{pid}-9.tmp"));
        fs::write(&unlisted, b"baskasi").unwrap();
        // Başka PID'in adını taşıyan kayıt: dokunulmaz.
        let other_pid = o.join(".pathfinder-77-0.tmp");
        fs::write(&other_pid, b"baskasi").unwrap();
        // Kimliği değişmiş dosya (silinip yerine başkası gelmiş): dokunulmaz.
        let replaced = o.join(format!(".pathfinder-{pid}-2.tmp"));
        fs::write(&replaced, b"eski").unwrap();
        let replaced_id = id_line(&replaced);
        fs::remove_file(&replaced).unwrap();
        fs::write(o.join("araya"), b"inode kaydirsin").unwrap();
        fs::write(&replaced, b"yeni").unwrap();
        // Sembolik bağ ve klasör: dokunulmaz.
        let link = o.join(format!(".pathfinder-{pid}-3.tmp"));
        std::os::unix::fs::symlink(&user, &link).unwrap();
        let dir = o.join(format!(".pathfinder-{pid}-4.tmp"));
        fs::create_dir(&dir).unwrap();
        // Göreli yol: dokunulmaz.
        let relative = PathBuf::from(format!(".pathfinder-{pid}-5.tmp"));

        let j = journal(
            data.path(),
            pid,
            now_secs(),
            &[
                p_line(&tmp),
                id_line(&tmp),
                p_line(&tmp2),
                p_line(&user),
                id_line(&user),
                p_line(&other_pid),
                replaced_id,
                p_line(&link),
                p_line(&dir),
                p_line(&relative),
            ],
        );
        let s = sweep(data.path());
        assert_eq!(s.removed, [tmp.clone(), tmp2.clone()]);
        assert_eq!((s.live, s.journals), (0, 1));
        assert!(!tmp.exists() && !tmp2.exists() && !j.exists());
        for kept in [&user, &unlisted, &other_pid, &replaced, &dir] {
            assert!(kept.exists(), "{kept:?}");
        }
        assert!(fs::symlink_metadata(&link).is_ok());
        assert_eq!(fs::read(&user).unwrap(), b"kullanici");
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_turned_out_to_be_taken_is_never_removed() {
        let data = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let pid = 4_000_005;
        // Aynı PID'li başka bir süreç (ör. başka bir PID ad alanı) bu adı önceden almış.
        let taken = out.path().join(format!(".pathfinder-{pid}-0.tmp"));
        fs::write(&taken, b"baskasinin").unwrap();
        journal(
            data.path(),
            pid,
            now_secs(),
            &[p_line(&taken), format!("X\t{}", encode(&taken).unwrap())],
        );
        let s = sweep(data.path());
        assert!(s.removed.is_empty());
        assert_eq!(fs::read(&taken).unwrap(), b"baskasinin");
    }

    #[cfg(unix)]
    #[test]
    fn intent_only_file_older_than_the_journal_is_kept() {
        let data = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let pid = 4_000_002;
        let old = out.path().join(format!(".pathfinder-{pid}-0.tmp"));
        fs::write(&old, b"eski").unwrap();
        // Defter dosyadan bir saat sonra açılmış gibi: bu dosya o defterin olamaz.
        journal(data.path(), pid, now_secs() + 3600, &[p_line(&old)]);
        let s = sweep(data.path());
        assert!(s.removed.is_empty());
        assert!(old.exists());
    }

    #[cfg(unix)]
    #[test]
    fn live_journal_and_its_pid_are_left_alone() {
        let data = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let pid = 4_000_003;
        let tmp = out.path().join(format!(".pathfinder-{pid}-0.tmp"));
        fs::write(&tmp, b"suruyor").unwrap();
        let live = journal(data.path(), pid, now_secs(), &[p_line(&tmp), id_line(&tmp)]);
        // Aynı PID'li eski (ölü) bir defter de var: canlı PID'e ait dosyaya yine dokunulmaz.
        let dead = data.path().join(format!("{pid}-0.{EXT}"));
        fs::write(
            &dead,
            format!("{HEADER}\t{pid}\t{}\n{}\n", now_secs(), p_line(&tmp)),
        )
        .unwrap();
        let holder = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&live)
            .unwrap();
        holder.lock().unwrap();
        let s = sweep(data.path());
        assert_eq!((s.live, s.journals), (1, 0));
        assert!(s.removed.is_empty());
        assert!(tmp.exists() && live.exists() && dead.exists());
        // Sahibi bitince (kilit düşünce) temizlenir.
        drop(holder);
        let s = sweep(data.path());
        assert_eq!(s.removed, std::slice::from_ref(&tmp));
        assert_eq!(s.journals, 2);
    }

    #[test]
    fn unknown_files_in_the_journal_dir_are_ignored() {
        let data = tempfile::tempdir().unwrap();
        fs::write(data.path().join("notlar.txt"), b"x").unwrap();
        fs::write(data.path().join(format!("bozuk.{EXT}")), b"baska bir sey").unwrap();
        fs::create_dir(data.path().join(format!("klasor.{EXT}"))).unwrap();
        let s = sweep(data.path());
        assert_eq!(s, Sweep::default());
        assert!(data.path().join(format!("bozuk.{EXT}")).exists());
        assert!(data.path().join("notlar.txt").exists());
        assert_eq!(sweep(&data.path().join("yok")), Sweep::default());
    }

    #[cfg(unix)]
    #[test]
    fn a_torn_last_line_does_not_stop_the_sweep() {
        let data = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let pid = 4_000_004;
        let tmp = out.path().join(format!(".pathfinder-{pid}-0.tmp"));
        fs::write(&tmp, b"x").unwrap();
        let j = journal(data.path(), pid, now_secs(), &[p_line(&tmp), id_line(&tmp)]);
        // Elektrik kesintisi: son satır yarım ve geçersiz baytlar.
        let mut f = OpenOptions::new().append(true).open(&j).unwrap();
        f.write_all(b"I\t12\t\xff\xfe").unwrap();
        drop(f);
        let s = sweep(data.path());
        assert_eq!(s.removed, [tmp]);
    }

    #[test]
    fn concurrent_sweeps_do_not_conflict() {
        let data = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let mut tmps = Vec::new();
        for k in 0..20u32 {
            let pid = 4_100_000 + k;
            let tmp = out.path().join(format!(".pathfinder-{pid}-0.tmp"));
            fs::write(&tmp, b"x").unwrap();
            let p = data.path().join(format!("{pid}-1.{EXT}"));
            fs::write(
                &p,
                format!("{HEADER}\t{pid}\t{}\n{}\n", now_secs(), p_line(&tmp)),
            )
            .unwrap();
            tmps.push(tmp);
        }
        let d = data.path().to_path_buf();
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let d = d.clone();
                std::thread::spawn(move || sweep(&d))
            })
            .collect();
        let total: usize = handles
            .into_iter()
            .map(|h| h.join().unwrap().removed.len())
            .sum();
        assert_eq!(total, 20);
        assert!(tmps.iter().all(|t| !t.exists()));
        assert_eq!(fs::read_dir(data.path()).unwrap().count(), 0);
    }
}
