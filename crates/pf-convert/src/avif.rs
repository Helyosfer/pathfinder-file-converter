//! AVIF okuma.
//!
//! AV1 çözme `avif-decode` (kornelski) ve onun kullandığı `rav1d` (dav1d'in Rust'a aktarımı)
//! ile yapılır. `avif-decode`'un kapsayıcı okuyucusu yalnızca tek parça, dönüşümsüz resimleri
//! anlıyor; bu yüzden kapsayıcıyı kendimiz okuruz (`isobmff`). Her AV1 parçası (tek resim,
//! her karo, saydamlık katmanı) en küçük geçerli AVIF olarak paketlenip ayrı ayrı çözülür.
//! Ardından karolar birleştirilir, saydamlık eklenir, kırpma/döndürme/aynalama dosyadaki
//! sırayla uygulanır ve renkler sRGB'ye çevrilir.

use avif_decode::{Decoder, Image};
use image::{DynamicImage, GenericImage, ImageBuffer};

use crate::isobmff::{bx, full, top_level_box, Meta, Prop, Reader};
use crate::raster::MAX_ALLOC;
use crate::tonemap::{self, Hdr, Transfer};
use crate::{color, ConvertError};

const ALPHA_URNS: [&[u8]; 2] = [
    b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha",
    b"urn:mpeg:hevc:2015:auxid:1",
];

/// Karolu resimde en çok karo sayısı. Kameralar birkaç düzine kullanır; sınır, binlerce
/// küçük karoyla belleği ve zamanı tüketen dosyalara karşıdır.
const MAX_TILES: usize = 4096;

pub(crate) fn decode(data: &[u8]) -> Result<DynamicImage, ConvertError> {
    let meta = top_level_box(data, b"meta")
        .and_then(Meta::parse)
        .ok_or(ConvertError::Decode)?;
    let primary = meta.primary;

    let mut icc = None;
    let mut primaries = None;
    let mut hdr = None;
    for p in meta.props_of(primary) {
        match *p {
            Prop::Icc(b) => icc = Some(b),
            Prop::Nclx {
                primaries: pr,
                transfer,
                ..
            } => {
                primaries = Some(pr);
                hdr = Transfer::from_cicp(transfer).map(|transfer| Hdr {
                    transfer,
                    primaries: pr,
                });
            }
            _ => {}
        }
    }

    let mut img = decode_item(data, &meta, primary, cicp_of(&meta, primary))?;
    if let Some(alpha_id) = alpha_item(&meta, primary) {
        // Saydamlık katmanı tek renklidir; matris kullanılmaz.
        let alpha = decode_item(data, &meta, alpha_id, None)?;
        let premultiplied = meta.refs_from(b"prem", primary).contains(&alpha_id);
        img = attach_alpha(img, &alpha, premultiplied)?;
    }
    img = transform(img, &meta, primary);

    // HDR (PQ/HLG): SDR sRGB'ye ton eşlenir; çıktı zaten sRGB olduğu için profil uygulanmaz.
    // Kazanç haritalı dosyalarda birincil öğe SDR tabandır ve buraya gelmez.
    if let Some(hdr) = hdr {
        return Ok(tonemap::to_sdr(img, &hdr));
    }

    // ICC profili varsa o geçerlidir; yoksa nclx kodları.
    Ok(match (icc, primaries.and_then(color::cicp_profile)) {
        (Some(icc), _) => color::to_srgb(img, Some(icc)),
        (None, Some(p)) => color::profile_to_srgb(img, &p),
        (None, None) => img,
    })
}

pub(crate) fn alpha_item(meta: &Meta, primary: u32) -> Option<u32> {
    meta.refs_to(b"auxl", primary).into_iter().find(|&id| {
        id != primary
            && meta
                .props_of(id)
                .any(|p| matches!(p, Prop::Aux(urn) if ALPHA_URNS.contains(urn)))
    })
}

/// Öğenin `nclx` kodları (ana renkler, ton eğrisi, matris).
fn cicp_of(meta: &Meta, id: u32) -> Option<[u16; 3]> {
    meta.props_of(id).find_map(|p| match *p {
        Prop::Nclx {
            primaries,
            transfer,
            matrix,
            ..
        } => Some([primaries, transfer, matrix]),
        _ => None,
    })
}

fn decode_item(
    data: &[u8],
    meta: &Meta,
    id: u32,
    cicp: Option<[u16; 3]>,
) -> Result<DynamicImage, ConvertError> {
    match &meta.kind(id).ok_or(ConvertError::Decode)? {
        b"av01" => decode_av1(data, meta, id, cicp_of(meta, id).or(cicp)),
        b"grid" => decode_grid(data, meta, id, cicp),
        // Başka kodlayıcıyla (JPEG, HEVC …) yazılmış öğe ya da bilinmeyen tür.
        _ => Err(ConvertError::Decode),
    }
}

/// 16 bitlik RGBA'ya göre bellek denetimi (en kötü durum).
pub(crate) fn check_size(w: u64, h: u64) -> Result<(), ConvertError> {
    if w == 0 || h == 0 {
        return Err(ConvertError::Decode);
    }
    if w.saturating_mul(h).saturating_mul(8) > MAX_ALLOC {
        return Err(ConvertError::TooLarge);
    }
    Ok(())
}

fn decode_av1(
    data: &[u8],
    meta: &Meta,
    id: u32,
    cicp: Option<[u16; 3]>,
) -> Result<DynamicImage, ConvertError> {
    let av1 = meta.item_data(data, id).ok_or(ConvertError::Decode)?;
    // Çözücü bellek ayırmadan önce boyutu AV1 dizi başlığından öğreniriz.
    let seq =
        avif_parse::AV1Metadata::parse_av1_bitstream(&av1).map_err(|_| ConvertError::Decode)?;
    check_size(
        u64::from(seq.max_frame_width.get()),
        u64::from(seq.max_frame_height.get()),
    )?;
    // `avif-decode` YCbCr → RGB matrisini yalnızca AV1 dizi başlığından okur; libavif
    // (avifenc) bu başlığa renk tanımı yazmaz, renk tanımı kapsayıcıdaki `nclx`'tedir. Başlıkta
    // tanım yoksa `nclx` kodları başlığa eklenir; yoksa çözücü BT.601 varsayar (BT.2020/BT.709
    // matrisli dosyalarda renkler kayardı). Eklenmiş başlık aynı boyutları vermezse ya da
    // çözülemezse özgün veriyle çözülür.
    let patched = cicp
        .and_then(|c| obu::with_color_description(&av1, c))
        .filter(|p| {
            avif_parse::AV1Metadata::parse_av1_bitstream(p).is_ok_and(|s| {
                (
                    s.max_frame_width,
                    s.max_frame_height,
                    s.bit_depth,
                    s.monochrome,
                ) == (
                    seq.max_frame_width,
                    seq.max_frame_height,
                    seq.bit_depth,
                    seq.monochrome,
                )
            })
        });
    if let Some(p) = patched {
        if let Ok(img) = run_decoder(&p) {
            return to_dynamic(img);
        }
    }
    to_dynamic(run_decoder(&av1)?)
}

fn run_decoder(av1: &[u8]) -> Result<Image, ConvertError> {
    Decoder::from_avif(&wrap(av1)?)
        .and_then(Decoder::to_image)
        .map_err(|e| match e {
            avif_decode::Error::Io(e) if e.kind() == std::io::ErrorKind::OutOfMemory => {
                ConvertError::TooLarge
            }
            _ => ConvertError::Decode,
        })
}

/// Tek bir AV1 parçasını en küçük geçerli AVIF dosyasına sarar.
fn wrap(av1: &[u8]) -> Result<Vec<u8>, ConvertError> {
    let len = u32::try_from(av1.len()).map_err(|_| ConvertError::TooLarge)?;
    let ftyp = bx(b"ftyp", b"avif\0\0\0\0avifmif1miaf");
    let meta = |offset: u32| {
        let hdlr = full(b"hdlr", 0, 0, b"\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0");
        let pitm = full(b"pitm", 0, 0, &[0, 1]);
        let infe = full(b"infe", 2, 0, b"\0\x01\0\0av01\0");
        let iinf = full(b"iinf", 0, 0, &[&[0, 1][..], &infe].concat());
        // Sürüm 0; kayma ve uzunluk 4'er bayt, taban yok; 1 öğe, 1 parça.
        let mut iloc = vec![0x44, 0x00, 0, 1, 0, 1, 0, 0, 0, 1];
        iloc.extend_from_slice(&offset.to_be_bytes());
        iloc.extend_from_slice(&len.to_be_bytes());
        let iloc = full(b"iloc", 0, 0, &iloc);
        full(b"meta", 0, 0, &[hdlr, pitm, iinf, iloc].concat())
    };
    let head = (ftyp.len() + meta(0).len() + 8) as u32;
    let mut out = ftyp;
    out.extend(meta(head));
    out.extend_from_slice(&(len.checked_add(8).ok_or(ConvertError::TooLarge)?).to_be_bytes());
    out.extend_from_slice(b"mdat");
    out.extend_from_slice(av1);
    Ok(out)
}

fn to_dynamic(img: Image) -> Result<DynamicImage, ConvertError> {
    fn buf<P: image::Pixel>(
        w: usize,
        h: usize,
        raw: Vec<P::Subpixel>,
    ) -> Option<ImageBuffer<P, Vec<P::Subpixel>>> {
        ImageBuffer::from_raw(u32::try_from(w).ok()?, u32::try_from(h).ok()?, raw)
    }
    let out = match img {
        Image::Rgb8(i) => {
            let (px, w, h) = i.into_contiguous_buf();
            buf(w, h, px.iter().flat_map(|p| [p.r, p.g, p.b]).collect())
                .map(DynamicImage::ImageRgb8)
        }
        Image::Rgba8(i) => {
            let (px, w, h) = i.into_contiguous_buf();
            buf(w, h, px.iter().flat_map(|p| [p.r, p.g, p.b, p.a]).collect())
                .map(DynamicImage::ImageRgba8)
        }
        Image::Gray8(i) => {
            let (px, w, h) = i.into_contiguous_buf();
            buf(w, h, px.iter().map(|p| p.value()).collect()).map(DynamicImage::ImageLuma8)
        }
        Image::Rgb16(i) => {
            let (px, w, h) = i.into_contiguous_buf();
            buf(w, h, px.iter().flat_map(|p| [p.r, p.g, p.b]).collect())
                .map(DynamicImage::ImageRgb16)
        }
        Image::Rgba16(i) => {
            let (px, w, h) = i.into_contiguous_buf();
            buf(w, h, px.iter().flat_map(|p| [p.r, p.g, p.b, p.a]).collect())
                .map(DynamicImage::ImageRgba16)
        }
        Image::Gray16(i) => {
            let (px, w, h) = i.into_contiguous_buf();
            buf(w, h, px.iter().map(|p| p.value()).collect()).map(DynamicImage::ImageLuma16)
        }
    };
    out.ok_or(ConvertError::Decode)
}

/// Karolu resim (ISO/IEC 23008-12 6.6.2.3): karolar satır satır dizilir, sonuç çıktı
/// boyutuna kırpılır.
fn decode_grid(
    data: &[u8],
    meta: &Meta,
    id: u32,
    cicp: Option<[u16; 3]>,
) -> Result<DynamicImage, ConvertError> {
    let (rows, cols, out_w, out_h) = grid_layout(data, meta, id)?;
    let tiles = meta.refs_from(b"dimg", id);
    if tiles.len() != (rows * cols) as usize || tiles.len() > MAX_TILES {
        return Err(ConvertError::Decode);
    }
    // Karonun kendisi karolu olamaz.
    if tiles.iter().any(|&t| meta.kind(t) != Some(*b"av01")) {
        return Err(ConvertError::Decode);
    }

    let tile_cicp = |t: u32| cicp_of(meta, t).or(cicp_of(meta, id)).or(cicp);
    let first = decode_av1(data, meta, tiles[0], tile_cicp(tiles[0]))?;
    let (tw, th) = (first.width(), first.height());
    let (cw, ch) = (
        tw.checked_mul(cols).ok_or(ConvertError::Decode)?,
        th.checked_mul(rows).ok_or(ConvertError::Decode)?,
    );
    if cw < out_w || ch < out_h {
        return Err(ConvertError::Decode);
    }
    check_size(u64::from(cw), u64::from(ch))?;
    let mut canvas = DynamicImage::new(cw, ch, first.color());
    paste(&mut canvas, &first, 0, 0)?;
    drop(first);
    for (i, &t) in tiles.iter().enumerate().skip(1) {
        let tile = decode_av1(data, meta, t, tile_cicp(t))?;
        if tile.width() != tw || tile.height() != th {
            return Err(ConvertError::Decode);
        }
        let (x, y) = ((i as u32 % cols) * tw, (i as u32 / cols) * th);
        paste(&mut canvas, &tile, x, y)?;
    }
    Ok(if (cw, ch) == (out_w, out_h) {
        canvas
    } else {
        canvas.crop_imm(0, 0, out_w, out_h)
    })
}

/// Karolu resmin tanımı: satır, sütun, çıktı genişliği ve yüksekliği. Çıktı boyutu bellek
/// sınırını aşıyorsa `TooLarge`.
pub(crate) fn grid_layout(
    data: &[u8],
    meta: &Meta,
    id: u32,
) -> Result<(u32, u32, u32, u32), ConvertError> {
    let desc = meta.item_data(data, id).ok_or(ConvertError::Decode)?;
    let mut r = Reader::new(&desc);
    let _version = r.u8().ok_or(ConvertError::Decode)?;
    let flags = r.u8().ok_or(ConvertError::Decode)?;
    let rows = u32::from(r.u8().ok_or(ConvertError::Decode)?) + 1;
    let cols = u32::from(r.u8().ok_or(ConvertError::Decode)?) + 1;
    let (out_w, out_h) = if flags & 1 == 1 {
        (r.u32(), r.u32())
    } else {
        (r.u16().map(u32::from), r.u16().map(u32::from))
    };
    let (out_w, out_h) = (
        out_w.ok_or(ConvertError::Decode)?,
        out_h.ok_or(ConvertError::Decode)?,
    );
    check_size(u64::from(out_w), u64::from(out_h))?;
    Ok((rows, cols, out_w, out_h))
}

/// Karolar için en çok karo sayısı (HEIC de kullanır).
pub(crate) const GRID_MAX_TILES: usize = MAX_TILES;

pub(crate) fn paste(
    canvas: &mut DynamicImage,
    tile: &DynamicImage,
    x: u32,
    y: u32,
) -> Result<(), ConvertError> {
    use DynamicImage as D;
    let r = match (canvas, tile) {
        (D::ImageLuma8(c), D::ImageLuma8(t)) => c.copy_from(t, x, y),
        (D::ImageRgb8(c), D::ImageRgb8(t)) => c.copy_from(t, x, y),
        (D::ImageRgba8(c), D::ImageRgba8(t)) => c.copy_from(t, x, y),
        (D::ImageLuma16(c), D::ImageLuma16(t)) => c.copy_from(t, x, y),
        (D::ImageRgb16(c), D::ImageRgb16(t)) => c.copy_from(t, x, y),
        (D::ImageRgba16(c), D::ImageRgba16(t)) => c.copy_from(t, x, y),
        // Karolar farklı biçimde kodlanmış: geçersiz dosya.
        _ => return Err(ConvertError::Decode),
    };
    r.map_err(|_| ConvertError::Decode)
}

pub(crate) fn attach_alpha(
    img: DynamicImage,
    alpha: &DynamicImage,
    premultiplied: bool,
) -> Result<DynamicImage, ConvertError> {
    if img.width() != alpha.width() || img.height() != alpha.height() {
        return Err(ConvertError::Decode);
    }
    let deep = matches!(
        img,
        DynamicImage::ImageLuma16(_) | DynamicImage::ImageRgb16(_) | DynamicImage::ImageRgba16(_)
    );
    Ok(if deep {
        let mut px = img.to_rgba16();
        for (p, a) in px.pixels_mut().zip(alpha.to_luma16().pixels()) {
            p[3] = a[0];
            if premultiplied {
                unpremultiply(&mut p.0, u32::from(u16::MAX));
            }
        }
        DynamicImage::ImageRgba16(px)
    } else {
        let mut px = img.to_rgba8();
        for (p, a) in px.pixels_mut().zip(alpha.to_luma8().pixels()) {
            p[3] = a[0];
            if premultiplied {
                unpremultiply(&mut p.0, u32::from(u8::MAX));
            }
        }
        DynamicImage::ImageRgba8(px)
    })
}

fn unpremultiply<T: Copy + Into<u32> + TryFrom<u32>>(p: &mut [T; 4], max: u32) {
    let a: u32 = p[3].into();
    if a == 0 || a == max {
        return;
    }
    for c in &mut p[..3] {
        let v = ((*c).into() * max / a).min(max);
        if let Ok(v) = T::try_from(v) {
            *c = v;
        }
    }
}

/// Kırpma (`clap`), döndürme (`irot`) ve aynalama (`imir`), dosyada sıralandıkları gibi.
pub(crate) fn transform(mut img: DynamicImage, meta: &Meta, id: u32) -> DynamicImage {
    for p in meta.props_of(id) {
        img = match *p {
            Prop::Crop(c) => match crop_rect(img.width(), img.height(), c) {
                Some((x, y, w, h)) => img.crop_imm(x, y, w, h),
                // Geçersiz kırpma bilgisi: resmin tamamı gösterilir.
                None => img,
            },
            // Saat yönünün tersine; `image` saat yönünde döndürür.
            Prop::Rotate(1) => img.rotate270(),
            Prop::Rotate(2) => img.rotate180(),
            Prop::Rotate(3) => img.rotate90(),
            // Eksen 0: üst ↔ alt; eksen 1: sol ↔ sağ (libavif ve libheif ile aynı).
            Prop::Mirror(0) => img.flipv(),
            Prop::Mirror(_) => img.fliph(),
            _ => img,
        };
    }
    img
}

/// `clap` kesirlerinden tam sayılı kırpma dikdörtgeni (x, y, genişlik, yükseklik). Merkez,
/// resmin ortasından kayma kadar ötededir. Köşe tam sayıya denk gelmezse aşağı yuvarlanır
/// (libheif ile aynı). Tam sayı olmayan boyut ya da resim dışına taşan kırpma geçersizdir.
fn crop_rect(w: u32, h: u32, c: [(i64, i64); 4]) -> Option<(u32, u32, u32, u32)> {
    let [(wn, wd), (hn, hd), (xn, xd), (yn, yd)] = c.map(|(n, d)| (i128::from(n), i128::from(d)));
    if wd <= 0 || hd <= 0 || xd <= 0 || yd <= 0 || wn % wd != 0 || hn % hd != 0 {
        return None;
    }
    let (cw, ch) = (wn / wd, hn / hd);
    // x0 = xn/xd + (w - cw)/2 = (2·xn + (w - cw)·xd) / (2·xd)
    let origin = |off_n: i128, off_d: i128, full: i128, size: i128| {
        (2 * off_n + (full - size) * off_d).div_euclid(2 * off_d)
    };
    let x0 = origin(xn, xd, i128::from(w), cw);
    let y0 = origin(yn, yd, i128::from(h), ch);
    let inside = cw > 0 && ch > 0 && x0 >= 0 && y0 >= 0;
    if !inside || x0 + cw > i128::from(w) || y0 + ch > i128::from(h) {
        return None;
    }
    Some((
        u32::try_from(x0).ok()?,
        u32::try_from(y0).ok()?,
        u32::try_from(cw).ok()?,
        u32::try_from(ch).ok()?,
    ))
}

mod obu {
    //! AV1 dizi başlığına (sequence header OBU, AV1 belirtimi 5.5) renk tanımı ekleme.

    /// Bit okuyucu (en anlamlı bit önce).
    struct Bits<'a> {
        b: &'a [u8],
        pos: usize,
    }

    impl Bits<'_> {
        fn f(&mut self, n: u32) -> Option<u64> {
            let mut v = 0u64;
            for _ in 0..n {
                let byte = *self.b.get(self.pos / 8)?;
                v = (v << 1) | u64::from((byte >> (7 - self.pos % 8)) & 1);
                self.pos += 1;
            }
            Some(v)
        }

        fn flag(&mut self) -> Option<bool> {
            self.f(1).map(|v| v == 1)
        }

        /// uvlc() (4.10.3).
        fn uvlc(&mut self) -> Option<()> {
            let mut zeros = 0;
            while !self.flag()? {
                zeros += 1;
                if zeros >= 32 {
                    return None;
                }
            }
            self.f(zeros).map(|_| ())
        }
    }

    fn leb128(b: &[u8]) -> Option<(u64, usize)> {
        let mut v = 0u64;
        for (i, &byte) in b.iter().take(8).enumerate() {
            v |= u64::from(byte & 0x7F) << (7 * i);
            if byte & 0x80 == 0 {
                return Some((v, i + 1));
            }
        }
        None
    }

    fn put_leb128(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let byte = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                out.push(byte);
                return;
            }
            out.push(byte | 0x80);
        }
    }

    /// `color_description_present_flag` bitinin dizi başlığı yükü içindeki yeri; bayrak zaten
    /// 1 ise ya da başlık okunamıyorsa `None`.
    fn color_flag_position(p: &[u8]) -> Option<usize> {
        let mut r = Bits { b: p, pos: 0 };
        let profile = r.f(3)?;
        r.f(1)?; // still_picture
        let reduced = r.flag()?;
        if reduced {
            r.f(5)?;
        } else {
            let timing = r.flag()?;
            let mut decoder_model = false;
            let mut delay_len = 0;
            if timing {
                r.f(32)?;
                r.f(32)?;
                if r.flag()? {
                    r.uvlc()?;
                }
                decoder_model = r.flag()?;
                if decoder_model {
                    delay_len = r.f(5)? as u32 + 1;
                    r.f(32)?;
                    r.f(10)?;
                }
            }
            let initial_delay = r.flag()?;
            for _ in 0..=r.f(5)? {
                r.f(12)?;
                if r.f(5)? > 7 {
                    r.f(1)?;
                }
                if decoder_model && r.flag()? {
                    r.f(delay_len)?;
                    r.f(delay_len)?;
                    r.f(1)?;
                }
                if initial_delay && r.flag()? {
                    r.f(4)?;
                }
            }
        }
        let wb = r.f(4)? as u32 + 1;
        let hb = r.f(4)? as u32 + 1;
        r.f(wb)?;
        r.f(hb)?;
        if !reduced && r.flag()? {
            r.f(7)?;
        }
        r.f(3)?; // 128×128 süper blok, filter intra, intra kenar süzgeci
        if !reduced {
            r.f(4)?; // interintra, masked, warped, dual filter
            let order_hint = r.flag()?;
            if order_hint {
                r.f(2)?;
            }
            let force_sct = if r.flag()? { 2 } else { r.f(1)? };
            if force_sct > 0 && !r.flag()? {
                r.f(1)?;
            }
            if order_hint {
                r.f(3)?;
            }
        }
        r.f(3)?; // superres, cdef, restoration
        let high = r.flag()?;
        if profile == 2 && high {
            r.f(1)?;
        }
        if profile != 1 {
            r.f(1)?; // mono_chrome
        }
        let at = r.pos;
        (!r.flag()?).then_some(at)
    }

    /// Dizi başlığında renk tanımı yoksa `cicp`'yi (ana renkler, ton eğrisi, matris) ekler.
    /// Değişiklik gerekmiyorsa ya da yapı okunamıyorsa `None` (çözücü veriyi olduğu gibi alır).
    pub(super) fn with_color_description(data: &[u8], cicp: [u16; 3]) -> Option<Vec<u8>> {
        let [cp, tc, mc] = cicp.map(|v| u8::try_from(v).ok());
        let (cp, tc, mc) = (cp?, tc?, mc?);
        // BT.709 + sRGB + özdeşlik birleşiminde başlığın geri kalanı değişir; dokunulmaz.
        if (cp, tc, mc) == (1, 13, 0) {
            return None;
        }
        let mut i = 0;
        while i < data.len() {
            let header = data[i];
            let kind = (header >> 3) & 0xF;
            let ext = header & 4 != 0;
            if header & 2 == 0 {
                return None; // boyutsuz OBU: AVIF'te olmaz
            }
            let hlen = 1 + usize::from(ext);
            let (size, n) = leb128(data.get(i + hlen..)?)?;
            let start = i + hlen + n;
            let end = start.checked_add(usize::try_from(size).ok()?)?;
            let payload = data.get(start..end)?;
            if kind == 1 {
                let at = color_flag_position(payload)?;
                // Yeni yük: bayrağa kadar, 1, cp, tc, mc (24 bit), bayraktan sonrası. 25 bit
                // eklenip 1 bit (eski bayrak) çıktığı için toplam 24 bit = 3 bayt büyür ve
                // sondaki hizalama bitleri yerinde kalır.
                let mut bits: Vec<bool> = (0..payload.len() * 8)
                    .map(|k| (payload[k / 8] >> (7 - k % 8)) & 1 == 1)
                    .collect();
                let mut ins = vec![true];
                for v in [cp, tc, mc] {
                    ins.extend((0..8).rev().map(|k| (v >> k) & 1 == 1));
                }
                bits.splice(at..=at, ins);
                let new: Vec<u8> = bits
                    .chunks(8)
                    .map(|c| c.iter().fold(0u8, |a, &b| (a << 1) | u8::from(b)))
                    .collect();
                let mut out = data[..i + hlen].to_vec();
                put_leb128(new.len() as u64, &mut out);
                out.extend_from_slice(&new);
                out.extend_from_slice(&data[end..]);
                return Some(out);
            }
            i = end;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_rect_follows_the_spec() {
        // 100×80 resmin ortasından 50×40.
        assert_eq!(
            crop_rect(100, 80, [(50, 1), (40, 1), (0, 1), (0, 1)]),
            Some((25, 20, 50, 40))
        );
        // Sağa 10, yukarı 5 kaydırılmış.
        assert_eq!(
            crop_rect(100, 80, [(50, 1), (40, 1), (10, 1), (-5, 1)]),
            Some((35, 15, 50, 40))
        );
        // Kesirli kayma tam sayıya denk geliyor: 99 genişlikten 50 → (49 + 2·(-1/2)) / 2 = 24.
        assert_eq!(
            crop_rect(99, 80, [(50, 1), (40, 1), (-1, 2), (0, 1)]),
            Some((24, 20, 50, 40))
        );
        // Tam sayıya denk gelmeyen köşe aşağı yuvarlanır: (99 - 50) / 2 = 24,5 → 24.
        assert_eq!(
            crop_rect(99, 80, [(50, 1), (40, 1), (0, 1), (0, 1)]),
            Some((24, 20, 50, 40))
        );
        // Tam sayı olmayan boyut, dışarı taşan, sıfır paydalı: geçersiz.
        assert_eq!(
            crop_rect(100, 80, [(101, 2), (40, 1), (0, 1), (0, 1)]),
            None
        );
        assert_eq!(
            crop_rect(100, 80, [(50, 1), (40, 1), (40, 1), (0, 1)]),
            None
        );
        assert_eq!(crop_rect(100, 80, [(50, 0), (40, 1), (0, 1), (0, 1)]), None);
        assert_eq!(
            crop_rect(100, 80, [(101, 1), (40, 1), (0, 1), (0, 1)]),
            None
        );
        assert_eq!(
            crop_rect(
                100,
                80,
                [
                    (i64::from(u32::MAX), 1),
                    (40, 1),
                    (i64::from(i32::MIN), 1),
                    (0, 1)
                ]
            ),
            None
        );
    }

    #[test]
    fn unpremultiply_restores_colour() {
        let mut p = [64u8, 32, 0, 128];
        unpremultiply(&mut p, 255);
        assert_eq!(p, [127, 63, 0, 128]);
        let mut clear = [9u8, 9, 9, 0];
        unpremultiply(&mut clear, 255);
        assert_eq!(clear, [9, 9, 9, 0]);
    }

    #[test]
    fn wrapped_av1_is_a_well_formed_file() {
        let f = wrap(b"AV1DATA").unwrap();
        let meta = Meta::parse(top_level_box(&f, b"meta").unwrap()).unwrap();
        assert_eq!(meta.kind(meta.primary), Some(*b"av01"));
        assert_eq!(meta.item_data(&f, meta.primary).unwrap(), b"AV1DATA");
    }

    #[test]
    fn colour_description_is_added_only_when_missing() {
        // avifenc'in yazdığı, renk tanımsız dizi başlığı (BT.2020 PQ 10 bit 4:4:4 deneme dosyası).
        let f = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/hdr_bands.avif"
        ))
        .unwrap();
        let meta = Meta::parse(top_level_box(&f, b"meta").unwrap()).unwrap();
        let av1 = meta.item_data(&f, meta.primary).unwrap();
        let p = obu::with_color_description(&av1, [9, 16, 9]).unwrap();
        assert_eq!(p.len(), av1.len() + 3);
        // Eklenen başlık yeniden okunabiliyor ve ikinci kez eklenmiyor.
        let a = avif_parse::AV1Metadata::parse_av1_bitstream(&av1).unwrap();
        let b = avif_parse::AV1Metadata::parse_av1_bitstream(&p).unwrap();
        assert_eq!(
            (a.max_frame_width, a.bit_depth),
            (b.max_frame_width, b.bit_depth)
        );
        assert!(obu::with_color_description(&p, [9, 16, 9]).is_none());
        // Bozuk ya da kesik veri paniğe yol açmaz.
        for cut in 0..av1.len().min(64) {
            let _ = obu::with_color_description(&av1[..cut], [9, 16, 9]);
        }
        assert!(obu::with_color_description(&av1, [1, 13, 0]).is_none());
    }

    #[test]
    fn garbage_is_a_decode_error() {
        assert_eq!(decode(b""), Err(ConvertError::Decode));
        assert_eq!(decode(&[0u8; 64]), Err(ConvertError::Decode));
    }
}
