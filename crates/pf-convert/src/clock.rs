//! Yerel tarih ve saat; standart kitaplık yalnız UTC bilir.

use pf_office::Moment;

#[cfg(unix)]
pub(crate) fn now() -> Option<Moment> {
    // SAFETY: `time` ve `localtime_r` yalnız verilen yerel değişkenlere yazar.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let t = libc::time(std::ptr::null_mut());
        if libc::localtime_r(&t, &mut tm).is_null() {
            return None;
        }
        tm
    };
    let n = |v: libc::c_int| u32::try_from(v).ok();
    Some(Moment {
        year: tm.tm_year + 1900,
        month: n(tm.tm_mon + 1)?,
        day: n(tm.tm_mday)?,
        hour: n(tm.tm_hour)?,
        minute: n(tm.tm_min)?,
        second: n(tm.tm_sec)?,
    })
}

#[cfg(windows)]
pub(crate) fn now() -> Option<Moment> {
    // SAFETY: `GetLocalTime` yalnız verilen yapıyı doldurur.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    Some(Moment {
        year: i32::from(t.wYear),
        month: u32::from(t.wMonth),
        day: u32::from(t.wDay),
        hour: u32::from(t.wHour),
        minute: u32::from(t.wMinute),
        second: u32::from(t.wSecond),
    })
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn now() -> Option<Moment> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn local_time_is_plausible() {
        let m = super::now().unwrap();
        assert!((2026..2200).contains(&m.year), "{m:?}");
        assert!((1..=12).contains(&m.month) && (1..=31).contains(&m.day));
        assert!(m.hour < 24 && m.minute < 60 && m.second <= 60);
    }
}
