//! Windows'a özgü küçük parçalar: süreç ağacını birlikte bitiren iş nesnesi, konsol penceresi
//! açmayan başlatma, ekran kartı adları, bellek ve dosya kimliği.
//!
//! Linux'taki `PR_SET_PDEATHSIG`'in karşılığı iş nesnesidir (Job Object): işçi ve onun başlattığı
//! `pf-ffmpeg` aynı nesnededir; nesnenin son tanıtıcısı kapanınca (uygulama kapansa, çökse ya da
//! Görev Yöneticisi'nden bitirilse de) Windows hepsini bitirir.

use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject, JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    OpenProcess, WaitForSingleObject, CREATE_NO_WINDOW, PROCESS_SYNCHRONIZE,
};

/// Alt süreç konsol penceresi açmasın (uygulama pencereli, `pf-ffmpeg` konsol programıdır).
pub fn no_window(cmd: &mut Command) {
    cmd.creation_flags(CREATE_NO_WINDOW);
}

/// Kapanınca içindeki bütün süreçleri bitiren iş nesnesi.
#[derive(Debug)]
pub struct Job(OwnedHandle);

impl Job {
    /// Yeni nesne açar ve `child`'ı içine alır. Alt süreç kendi alt süreçlerini bundan sonra
    /// başlatmalıdır: onlar da kendiliğinden aynı nesneye girer.
    pub fn adopt(child: &Child) -> io::Result<Job> {
        Self::adopt_limited(child, None)
    }

    /// `most`: nesnedeki her sürecin ayırabileceği en çok bellek (bayt). Aşan ayırma başarısız olur.
    pub fn adopt_limited(child: &Child, most: Option<u64>) -> io::Result<Job> {
        // SAFETY: boş öznitelik ve ad geçerlidir; dönen tanıtıcı denetlenir ve sahiplenilir.
        let job = unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            Job(OwnedHandle::from_raw_handle(h))
        };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if let Some(most) = most {
            info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            info.ProcessMemoryLimit = usize::try_from(most).unwrap_or(usize::MAX);
        }
        // SAFETY: yapı ve boyutu birbirini tutar, iki tanıtıcı da çağrı boyunca açıktır.
        let ok = unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            ) != 0
                && AssignProcessToJobObject(job.0.as_raw_handle(), child.as_raw_handle()) != 0
        };
        if ok {
            Ok(job)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Nesnedeki süreçlerin beklenebilir tanıtıcıları (en çok 64; dönüşüm ağacı 2–3 süreçtir).
    fn processes(&self) -> Vec<OwnedHandle> {
        #[repr(C)]
        struct List {
            head: JOBOBJECT_BASIC_PROCESS_ID_LIST,
            rest: [usize; 63],
        }
        let mut list = List {
            head: JOBOBJECT_BASIC_PROCESS_ID_LIST::default(),
            rest: [0; 63],
        };
        // SAFETY: arabellek ve boyutu birbirini tutar; dönen uzunluk istenmez.
        let ok = unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicProcessIdList,
                (&raw mut list).cast(),
                size_of::<List>() as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Vec::new();
        }
        let n = (list.head.NumberOfProcessIdsInList as usize).min(64);
        std::iter::once(list.head.ProcessIdList[0])
            .chain(list.rest)
            .take(n)
            .filter_map(|pid| {
                // SAFETY: yalnızca bekleme hakkı istenir; tanıtıcı denetlenir ve sahiplenilir.
                unsafe {
                    let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid as u32);
                    (!h.is_null()).then(|| OwnedHandle::from_raw_handle(h))
                }
            })
            .collect()
    }

    /// Kalan süreçleri bitirir ve gerçekten bitmelerini (en çok 3 sn) bekler: açık dosyaları
    /// ancak o zaman silinebilir.
    pub fn terminate(&self) {
        // Nesnenin sayacı süreç dosyalarını kapatmadan düşebilir: süreçlerin kendisi beklenir.
        let processes = self.processes();
        // SAFETY: tanıtıcı geçerlidir.
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
        let end = Instant::now() + Duration::from_secs(3);
        for p in &processes {
            let left = end.saturating_duration_since(Instant::now()).as_millis() as u32;
            // SAFETY: tanıtıcı bekleme hakkıyla açıldı ve hâlâ açıktır.
            unsafe { WaitForSingleObject(p.as_raw_handle(), left) };
        }
    }
}

/// Ekran kartlarının adları, yinelenmeden (Windows her çıkış için ayrı kayıt verir).
pub fn adapters() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for i in 0.. {
        let mut d = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: `cb` yapının boyutudur; aygıt adı istenmez.
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), i, &mut d, 0) } == 0 {
            break;
        }
        let end = d.DeviceString.iter().position(|c| *c == 0);
        let name = String::from_utf16_lossy(&d.DeviceString[..end.unwrap_or(0)]);
        let name = name.trim().to_owned();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// Toplam fiziksel bellek (MB); okunamazsa 0.
pub fn memory_mb() -> u64 {
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` yapının boyutudur.
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        0
    } else {
        m.ullTotalPhys / (1024 * 1024)
    }
}

/// Dosyanın ya da klasörün kimliği (birim seri numarası, dosya numarası); bağ izlenmez.
pub(crate) fn file_id(path: &Path) -> Option<(u64, u64)> {
    let f = std::fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: tanıtıcı açıktır, yapı çağrı boyunca yaşar.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } == 0 {
        return None;
    }
    let index = u64::from(i.nFileIndexHigh) << 32 | u64::from(i.nFileIndexLow);
    Some((u64::from(i.dwVolumeSerialNumber), index))
}

/// Kullanıcının seçtiği bölge biçimi (Ayarlar → Saat ve dil → Dil ve bölge), ör. `tr-TR`.
pub fn region() -> Option<String> {
    let mut name = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
                               // SAFETY: arabellek ve uzunluğu birbirini tutar.
    let n = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
    // Dönen uzunluk sondaki sıfırı da sayar.
    let n = usize::try_from(n).ok()?.checked_sub(1)?;
    Some(String::from_utf16_lossy(&name[..n]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;
    use windows_sys::Win32::System::JobObjects::{
        JobObjectBasicAccountingInformation, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    };

    fn active(job: &Job) -> u32 {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: yapı ve boyutu birbirini tutar; dönen uzunluk istenmez.
        let ok = unsafe {
            QueryInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            0
        } else {
            info.ActiveProcesses
        }
    }

    fn sleeper() -> Command {
        let mut c = Command::new("cmd");
        c.args(["/c", "ping -n 60 127.0.0.1 >nul"])
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        no_window(&mut c);
        c
    }

    #[test]
    fn dropping_the_job_kills_the_whole_tree() {
        let mut child = sleeper().spawn().unwrap();
        let job = Job::adopt(&child).unwrap();
        assert!(active(&job) >= 1);
        drop(job);
        let t = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(t.elapsed() < Duration::from_secs(5), "süreç yaşıyor");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn terminate_waits_for_every_process() {
        let mut child = sleeper().spawn().unwrap();
        let job = Job::adopt(&child).unwrap();
        // `cmd`, `ping`'i nesneye alındıktan sonra da başlatmış olabilir: ikisi de bitmeli.
        std::thread::sleep(Duration::from_millis(300));
        job.terminate();
        assert_eq!(active(&job), 0);
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn file_identity_follows_the_file_not_the_name() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        std::fs::write(&a, "1").unwrap();
        let id = file_id(&a).unwrap();
        std::fs::rename(&a, &b).unwrap();
        assert_eq!(file_id(&b), Some(id));
        std::fs::write(&a, "2").unwrap();
        assert_ne!(file_id(&a), Some(id));
        assert!(file_id(d.path()).is_some());
        assert_eq!(file_id(&d.path().join("yok")), None);
    }

    #[test]
    fn region_is_known() {
        let r = region().unwrap();
        assert!(r.len() >= 2 && !r.contains('\0'), "{r:?}");
    }

    #[test]
    fn memory_is_known() {
        assert!(memory_mb() > 512);
    }
}
