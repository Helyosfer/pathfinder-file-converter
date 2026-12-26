//! MP3 yazıcı (LAME 4.1). VBR, `-V 2` (~190 kbit/s): çoğu dinleyicide kaynaktan ayırt
//! edilemeyen, yaygın varsayılan. İkiden çok kanal stereoya indirilir; MP3'ün desteklemediği
//! örnekleme hızlarını (88.2/96 kHz vb.) LAME kendisi uygun hıza çevirir.
//!
//! Dosya başına ID3v2.3 etiketi, ardından LAME'in boş Xing/Info karesi yazılır; o kare sonda
//! doldurulur (süre ve sarma bilgisi, oynatıcıların süreyi doğru göstermesi ve boşluksuz
//! çalması için).
//!
//! LGPL uyumu için LAME ana ikiliye statik bağlanmaz: çalışma zamanında ikilinin yanındaki
//! paylaşımlı kütüphane (`libmp3lame.so.0` / `libmp3lame.dll`, `scripts/build-lame.sh`)
//! `dlopen` / `LoadLibraryW` ile yüklenir; bulunamazsa yalnızca MP3 hedefi `MissingComponent`
//! döner, uygulamanın geri kalanı çalışmaya devam eder.

#[cfg(unix)]
use std::ffi::CString;
use std::ffi::{c_int, c_void, CStr};
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::ptr;
use std::sync::OnceLock;

use super::decode::Info;
use super::{tags, Mix};
use crate::ConvertError;

/// `lame.h` içinde `vbr_mode_e::vbr_mtrh` (hızlı VBR, `--vbr-new`).
const VBR_MTRH: c_int = 4;
/// `-V 2` ve algoritma kalitesi 2 (`Quality::NearBest`).
const QUALITY_NEAR_BEST: c_int = 2;

#[cfg(target_os = "linux")]
const LIB_NAME: &str = "libmp3lame.so.0";
#[cfg(target_os = "macos")]
const LIB_NAME: &str = "libmp3lame.0.dylib";
#[cfg(windows)]
const LIB_NAME: &str = "libmp3lame.dll";

struct LameLib {
    _handle: *mut c_void,
    init: unsafe extern "C" fn() -> *mut c_void,
    close: unsafe extern "C" fn(*mut c_void) -> c_int,
    set_num_channels: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    set_in_samplerate: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    set_vbr: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    set_vbr_q: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    set_quality: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    set_write_vbr_tag: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    init_params: unsafe extern "C" fn(*mut c_void) -> c_int,
    encode_buffer_int: unsafe extern "C" fn(
        *mut c_void,
        *const c_int,
        *const c_int,
        c_int,
        *mut u8,
        c_int,
    ) -> c_int,
    encode_flush: unsafe extern "C" fn(*mut c_void, *mut u8, c_int) -> c_int,
    get_lametag_frame: unsafe extern "C" fn(*const c_void, *mut u8, usize) -> usize,
}

// Kütüphane tutamacı süreç ömrü boyunca yalnızca okunur işlev işaretçileri taşır.
unsafe impl Send for LameLib {}
unsafe impl Sync for LameLib {}

static LAME_LIB: OnceLock<Option<LameLib>> = OnceLock::new();

fn lame_lib() -> Result<&'static LameLib, ConvertError> {
    LAME_LIB
        .get_or_init(load_lame)
        .as_ref()
        .ok_or(ConvertError::MissingComponent)
}

fn load_lame() -> Option<LameLib> {
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var_os("PF_LAME") {
        // Testlerde `PF_LAME` açıkça verildiyse sistem kütüphanesine sessizce düşülmez.
        return try_open(&PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(LIB_NAME);
            if sibling.is_file() {
                if let Some(lib) = try_open(&sibling) {
                    return Some(lib);
                }
            }
        }
    }
    // Kullanıcının sisteme kurduğu kendi LGPL `libmp3lame` kütüphanesiyle değiştirilebilmesi için.
    try_open(&PathBuf::from(LIB_NAME))
}

#[cfg(unix)]
fn try_open(path: &std::path::Path) -> Option<LameLib> {
    use std::os::unix::ffi::OsStrExt;
    let cpath = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: Geçerli sonlandırılmış C dizesi; başarısızsa null döner.
    let handle = unsafe { libc::dlopen(cpath.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if handle.is_null() {
        return None;
    }
    unsafe fn sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
        let p = libc::dlsym(handle, name.as_ptr());
        if p.is_null() {
            return None;
        }
        Some(std::mem::transmute_copy(&p))
    }
    let loaded = unsafe { resolve_symbols(handle, sym) };
    if loaded.is_none() {
        // SAFETY: Geçerli `dlopen` tutamacı.
        unsafe { libc::dlclose(handle) };
    }
    loaded
}

#[cfg(windows)]
fn try_open(path: &std::path::Path) -> Option<LameLib> {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> c_int;
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { LoadLibraryW(wide.as_ptr()) };
    if handle.is_null() {
        return None;
    }
    unsafe fn sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
        let p = GetProcAddress(handle, name.as_ptr());
        if p.is_null() {
            return None;
        }
        Some(std::mem::transmute_copy(&p))
    }
    let loaded = unsafe { resolve_symbols(handle, sym) };
    if loaded.is_none() {
        unsafe { FreeLibrary(handle) };
    }
    loaded
}

unsafe fn resolve_symbols(
    handle: *mut c_void,
    sym: unsafe fn(*mut c_void, &CStr) -> Option<*const c_void>,
) -> Option<LameLib> {
    macro_rules! load {
        ($name:literal, $ty:ty) => {{
            let raw = sym(
                handle,
                CStr::from_bytes_with_nul(concat!($name, "\0").as_bytes()).ok()?,
            )?;
            std::mem::transmute::<*const c_void, $ty>(raw)
        }};
    }
    Some(LameLib {
        _handle: handle,
        init: load!("lame_init", unsafe extern "C" fn() -> *mut c_void),
        close: load!("lame_close", unsafe extern "C" fn(*mut c_void) -> c_int),
        set_num_channels: load!(
            "lame_set_num_channels",
            unsafe extern "C" fn(*mut c_void, c_int) -> c_int
        ),
        set_in_samplerate: load!(
            "lame_set_in_samplerate",
            unsafe extern "C" fn(*mut c_void, c_int) -> c_int
        ),
        set_vbr: load!(
            "lame_set_VBR",
            unsafe extern "C" fn(*mut c_void, c_int) -> c_int
        ),
        set_vbr_q: load!(
            "lame_set_VBR_q",
            unsafe extern "C" fn(*mut c_void, c_int) -> c_int
        ),
        set_quality: load!(
            "lame_set_quality",
            unsafe extern "C" fn(*mut c_void, c_int) -> c_int
        ),
        set_write_vbr_tag: load!(
            "lame_set_bWriteVbrTag",
            unsafe extern "C" fn(*mut c_void, c_int) -> c_int
        ),
        init_params: load!(
            "lame_init_params",
            unsafe extern "C" fn(*mut c_void) -> c_int
        ),
        encode_buffer_int: load!(
            "lame_encode_buffer_int",
            unsafe extern "C" fn(
                *mut c_void,
                *const c_int,
                *const c_int,
                c_int,
                *mut u8,
                c_int,
            ) -> c_int
        ),
        encode_flush: load!(
            "lame_encode_flush",
            unsafe extern "C" fn(*mut c_void, *mut u8, c_int) -> c_int
        ),
        get_lametag_frame: load!(
            "lame_get_lametag_frame",
            unsafe extern "C" fn(*const c_void, *mut u8, usize) -> usize
        ),
    })
}

/// Tek bir LAME kodlayıcı oturumu; bırakıldığında `lame_close` ile temizlenir.
struct LameCtx {
    lib: &'static LameLib,
    ptr: *mut c_void,
}

impl Drop for LameCtx {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: `self.ptr` `lame_init` ile açıldı ve yalnızca burada kapatılır.
            unsafe { (self.lib.close)(self.ptr) };
            self.ptr = ptr::null_mut();
        }
    }
}

pub(crate) struct Encoder<W: Write + Seek> {
    out: W,
    ctx: LameCtx,
    mix: Mix,
    /// Xing/Info karesinin dosyadaki yeri (ID3v2 etiketinin hemen ardı).
    lame_tag_at: u64,
    buf: Vec<u8>,
    left: Vec<c_int>,
    right: Vec<c_int>,
}

impl<W: Write + Seek> Encoder<W> {
    pub fn new(mut out: W, info: &Info) -> Result<Self, ConvertError> {
        let lib = lame_lib()?;
        let mix = if info.channels <= 2 {
            Mix::same(info.channels)
        } else {
            Mix::stereo(info.channels, info.layout)
        };
        let ptr = unsafe { (lib.init)() };
        if ptr.is_null() {
            return Err(ConvertError::Encode);
        }
        let ctx = LameCtx { lib, ptr };
        let ok = |rc: c_int| {
            if rc >= 0 {
                Ok(())
            } else {
                Err(ConvertError::Encode)
            }
        };
        let rate = c_int::try_from(info.rate).map_err(|_| ConvertError::Encode)?;
        // SAFETY: `ctx.ptr` geçerli `lame_global_flags` örneği; ayarlar `lame_init_params` öncesi verilir.
        unsafe {
            ok((lib.set_num_channels)(ctx.ptr, mix.out_channels() as c_int))?;
            ok((lib.set_in_samplerate)(ctx.ptr, rate))?;
            ok((lib.set_vbr)(ctx.ptr, VBR_MTRH))?;
            ok((lib.set_vbr_q)(ctx.ptr, QUALITY_NEAR_BEST))?;
            ok((lib.set_quality)(ctx.ptr, QUALITY_NEAR_BEST))?;
            ok((lib.set_write_vbr_tag)(ctx.ptr, 1))?;
            ok((lib.init_params)(ctx.ptr))?;
        }
        let mut lame_tag_at = 0;
        if let Some(id3) = tags::id3(&info.tags) {
            out.write_all(&id3)
                .map_err(|e| ConvertError::from_write(&e))?;
            lame_tag_at = id3.len() as u64;
        }
        Ok(Encoder {
            out,
            ctx,
            mix,
            lame_tag_at,
            buf: Vec::new(),
            left: Vec::new(),
            right: Vec::new(),
        })
    }
}

fn write_out(out: &mut impl Write, buf: &[u8]) -> Result<(), ConvertError> {
    out.write_all(buf).map_err(|e| ConvertError::from_write(&e))
}

impl<W: Write + Seek> super::Encoder for Encoder<W> {
    fn merges_channels(&self) -> bool {
        self.mix.merges()
    }

    fn write(&mut self, samples: &[i32]) -> Result<(), ConvertError> {
        let stereo = self.mix.out_channels() == 2;
        let Self {
            out,
            ctx,
            mix,
            buf,
            left,
            right,
            ..
        } = &mut *self;
        let mixed = mix.apply(samples);
        // LAME'in önerdiği en kötü durum çıktı boyu: 1.25 × örnek + 7200.
        for chunk in mixed.chunks(if stereo { 2 * 8192 } else { 8192 }) {
            let frames = if stereo { chunk.len() / 2 } else { chunk.len() };
            let need = frames * 5 / 4 + 7200;
            buf.resize(need, 0);
            let n = if stereo {
                left.clear();
                right.clear();
                for f in chunk.as_chunks::<2>().0 {
                    left.push(f[0] as c_int);
                    right.push(f[1] as c_int);
                }
                // SAFETY: `left` ve `right` `frames` elemanlı, `buf` en az `need` bayt.
                unsafe {
                    (ctx.lib.encode_buffer_int)(
                        ctx.ptr,
                        left.as_ptr(),
                        right.as_ptr(),
                        frames as c_int,
                        buf.as_mut_ptr(),
                        buf.len() as c_int,
                    )
                }
            } else {
                left.clear();
                left.extend(chunk.iter().map(|&s| s as c_int));
                // SAFETY: Tek kanalda LAME sol kanalı kullanır; iki işaretçi de geçerli.
                unsafe {
                    (ctx.lib.encode_buffer_int)(
                        ctx.ptr,
                        left.as_ptr(),
                        left.as_ptr(),
                        frames as c_int,
                        buf.as_mut_ptr(),
                        buf.len() as c_int,
                    )
                }
            };
            if n < 0 {
                return Err(ConvertError::Encode);
            }
            write_out(out, &buf[..n as usize])?;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<(), ConvertError> {
        self.buf.resize(7200, 0);
        // SAFETY: `ctx.ptr` geçerli, `buf` 7200 bayt (LAME önerisi).
        let n = unsafe {
            (self.ctx.lib.encode_flush)(
                self.ctx.ptr,
                self.buf.as_mut_ptr(),
                self.buf.len() as c_int,
            )
        };
        if n < 0 {
            return Err(ConvertError::Encode);
        }
        write_out(&mut self.out, &self.buf[..n as usize])?;
        // SAFETY: `lame_encode_flush` sonrası Xing/LAME karesi boyutu sorulup doldurulur.
        let need = unsafe { (self.ctx.lib.get_lametag_frame)(self.ctx.ptr, ptr::null_mut(), 0) };
        if need > 0 {
            let mut tag = vec![0u8; need];
            let written = unsafe {
                (self.ctx.lib.get_lametag_frame)(self.ctx.ptr, tag.as_mut_ptr(), tag.len())
            };
            if written > 0 && written <= tag.len() {
                (|| {
                    self.out.seek(SeekFrom::Start(self.lame_tag_at))?;
                    self.out.write_all(&tag[..written])?;
                    self.out.seek(SeekFrom::End(0))?;
                    Ok(())
                })()
                .map_err(|e: std::io::Error| ConvertError::from_write(&e))?;
            }
        }
        self.out.flush().map_err(|e| ConvertError::from_write(&e))
    }
}
