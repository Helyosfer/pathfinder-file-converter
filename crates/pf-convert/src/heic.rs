//! HEIC/HEIF (iPhone fotoğrafları) çözme. Kılavuz karolar, döndürme/aynalama (`irot`,
//! `imir`) ve kırpma (`clap`) çözücüde uygulanır; EXIF yönü HEIF'te bilgi amaçlıdır ve
//! ayrıca uygulanmaz (libheif ile aynı davranış).
//!
//! İki yol vardır:
//! - 8 bit SDR: `zune-heic` (libheif ile bit bit aynı).
//! - 8 bitten derin (10/12 bit) ya da HDR (PQ/HLG): kapsayıcıyı AVIF'teki gibi kendimiz okuruz
//!   (`isobmff`), her HEVC parçası `heifer-hevc-dec` ile çözülür; YCbCr → RGB dönüşümü,
//!   karolar, saydamlık ve dönüşümler bizde. HDR resimler `tonemap` ile SDR sRGB'ye çevrilir.

use image::{DynamicImage, GrayAlphaImage, GrayImage, RgbImage, RgbaImage};
use zune_heic::zune_core::bytestream::ZCursor;
use zune_heic::zune_core::colorspace::ColorSpace;
use zune_heic::zune_core::options::DecoderOptions;
use zune_heic::HeifDecoder;

use crate::avif::{alpha_item, attach_alpha, check_size, grid_layout, paste, transform};
use crate::isobmff::{top_level_box, Meta, Prop};
use crate::raster::MAX_ALLOC;
use crate::tonemap::{self, Hdr, Transfer};
use crate::{avif, color, ConvertError};

/// Kenar sınırı: iPhone panoramaları 16000 pikseli aşabilir; asıl koruma bellek sınırıdır.
const MAX_SIDE: usize = 65_535;
/// Sıkıştırılmış resim verisi sınırı (48 MP fotoğraflar 16 MiB varsayılanına yaklaşır).
const MAX_DATA: usize = 256 * 1024 * 1024;

pub(crate) struct Decoded {
    pub image: DynamicImage,
    pub icc: Option<Vec<u8>>,
}

pub(crate) fn decode(data: &[u8]) -> Result<Decoded, ConvertError> {
    if let Some(meta) = top_level_box(data, b"meta").and_then(Meta::parse) {
        if needs_deep_path(&meta) {
            return deep::decode(data, &meta);
        }
    }
    // zune-heic 8 bitten derin HEVC'yi reddeder. Buraya ancak kapsayıcısı okunamayan bir dosya
    // gelebilir; kullanıcıya "bozuk" yerine gerçek nedeni söyleriz.
    if high_bit_depth(data) {
        return Err(ConvertError::HighBitDepth);
    }
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(usize::from(u8::MAX)) as u8;
    let options = DecoderOptions::default()
        .set_max_width(MAX_SIDE)
        .set_max_height(MAX_SIDE)
        .set_hevc_max_mdat_size(MAX_DATA)
        .set_num_threads(threads);
    let mut dec = HeifDecoder::new_with_options(ZCursor::new(data), options);
    dec.decode_headers().map_err(|_| ConvertError::Decode)?;
    let (w, h) = (dec.width(), dec.height());
    let (Some(w), Some(h)) = (w, h) else {
        return Err(ConvertError::Decode);
    };
    if (w as u64) * (h as u64) * 4 > MAX_ALLOC {
        return Err(ConvertError::TooLarge);
    }
    let px = dec.decode().map_err(|_| ConvertError::Decode)?;
    // Renk uzayı ya ICC profiliyle (iPhone) ya da `nclx` kodlarıyla (bazı Android telefonlar)
    // bildirilir; ICC varsa o geçerlidir.
    let icc = dec
        .icc_data()
        .cloned()
        .or_else(|| nclx_profile(data).and_then(|p| p.encode().ok()));
    let (w, h) = (w as u32, h as u32);
    let image = match dec.colorspace() {
        Some(ColorSpace::RGB) => RgbImage::from_raw(w, h, px).map(DynamicImage::ImageRgb8),
        Some(ColorSpace::RGBA) => RgbaImage::from_raw(w, h, px).map(DynamicImage::ImageRgba8),
        Some(ColorSpace::Luma) => GrayImage::from_raw(w, h, px).map(DynamicImage::ImageLuma8),
        Some(ColorSpace::LumaA) => {
            GrayAlphaImage::from_raw(w, h, px).map(DynamicImage::ImageLumaA8)
        }
        _ => None,
    }
    .ok_or(ConvertError::Decode)?;
    Ok(Decoded { image, icc })
}

/// `meta` kutusundaki `nclx` renk bilgilerinin hepsi aynı geniş renk uzayını (Display P3,
/// BT.2020 …) söylüyorsa o uzayın profili. sRGB/BT.709 (1) ya da belirtilmemiş (2) için
/// dönüşüm gerekmez.
fn nclx_profile(data: &[u8]) -> Option<moxcms::ColorProfile> {
    let meta = top_level_box(data, b"meta")?;
    let mut primaries = None;
    let mut i = 0;
    while let Some(at) = find(&meta[i..], b"colrnclx") {
        let p = meta.get(i + at + 8..i + at + 10)?;
        let p = u16::from_be_bytes([p[0], p[1]]);
        match primaries {
            None => primaries = Some(p),
            Some(q) if q != p => return None,
            _ => {}
        }
        i += at + 8;
    }
    color::cicp_profile(primaries?)
}

/// `meta` içindeki HEVC yapılandırma kayıtlarından (`hvcC`) biri 8 bitten derinse `true`.
/// Kayıtta parlaklık bit derinliği 17. baytın alt üç bitindedir (ISO/IEC 14496-15).
fn high_bit_depth(data: &[u8]) -> bool {
    let Some(meta) = top_level_box(data, b"meta") else {
        return false;
    };
    let mut i = 0;
    while let Some(at) = find(&meta[i..], b"hvcC") {
        let rec = i + at + 4;
        let luma = meta.get(rec + 17).map_or(0, |b| b & 7);
        let chroma = meta.get(rec + 18).map_or(0, |b| b & 7);
        if luma > 0 || chroma > 0 {
            return true;
        }
        i = rec;
    }
    false
}

/// Birincil resim (ya da karoları) 8 bitten derin HEVC ise ya da `nclx` HDR ton eğrisi (PQ/HLG)
/// bildiriyorsa `true`: bunlar `zune-heic` yerine derin yoldan çözülür.
fn needs_deep_path(meta: &Meta) -> bool {
    let p = meta.primary;
    let coded = match meta.kind(p) {
        Some(k) if &k == b"hvc1" => vec![p],
        Some(k) if &k == b"grid" => meta.refs_from(b"dimg", p),
        _ => return false,
    };
    let hdr = deep::colour(meta, p).is_some_and(|n| Transfer::from_cicp(n.transfer).is_some());
    hdr || coded.iter().any(|&id| {
        meta.props_of(id)
            .any(|pr| matches!(pr, Prop::HvcC(c) if hvcc_depth(c) > 8))
    })
}

/// `hvcC` kaydındaki parlaklık/renklilik bit derinliklerinin büyüğü (ISO/IEC 14496-15 8.3.3).
fn hvcc_depth(rec: &[u8]) -> u8 {
    let luma = rec.get(17).map_or(0, |b| b & 7);
    let chroma = rec.get(18).map_or(0, |b| b & 7);
    8 + luma.max(chroma)
}

mod deep {
    //! 8 bitten derin / HDR HEIC yolu.
    use super::*;
    use heifer_hevc_dec::{decode_picture, DecodeOptions, Frame};
    use image::{ImageBuffer, Luma, Rgb};
    use rayon::prelude::*;

    /// Öğenin renk tanımı (`colr` / `nclx`); yoksa HEVC VUI'deki değerler kullanılır.
    #[derive(Clone, Copy)]
    pub(super) struct Nclx {
        primaries: u16,
        pub(super) transfer: u16,
        matrix: u16,
        full_range: bool,
    }

    /// Birincil resmin renk tanımı: `nclx` özelliği; yoksa (bazı kameralar) ilk HEVC
    /// parçasının dizi parametre kümesindeki VUI.
    pub(super) fn colour(meta: &Meta, primary: u32) -> Option<Nclx> {
        nclx_of(meta, primary).or_else(|| {
            let first = match &meta.kind(primary)? {
                b"grid" => *meta.refs_from(b"dimg", primary).first()?,
                _ => primary,
            };
            let hvcc = meta.props_of(first).find_map(|p| match *p {
                Prop::HvcC(c) => Some(c),
                _ => None,
            })?;
            vui_colour(hvcc)
        })
    }

    /// `hvcC`'deki ilk SPS'in VUI renk alanları (renk tanımı yoksa `None`).
    fn vui_colour(hvcc: &[u8]) -> Option<Nclx> {
        use heifer_hevc_dec::nal::NalUnit;
        use heifer_hevc_dec::params::Sps;
        let mut r = crate::isobmff::Reader::new(hvcc.get(22..)?);
        for _ in 0..r.u8()? {
            let kind = r.u8()? & 0x3F;
            for _ in 0..r.u16()? {
                let n = usize::from(r.u16()?);
                let nal = r.bytes(n)?;
                if kind == 33 {
                    let vui = Sps::parse(&NalUnit::parse(nal).ok()?.rbsp).ok()?.vui?;
                    if (
                        vui.colour_primaries,
                        vui.transfer_characteristics,
                        vui.matrix_coeffs,
                    ) == (2, 2, 2)
                    {
                        return None;
                    }
                    return Some(Nclx {
                        primaries: u16::from(vui.colour_primaries),
                        transfer: u16::from(vui.transfer_characteristics),
                        matrix: u16::from(vui.matrix_coeffs),
                        full_range: vui.video_full_range_flag,
                    });
                }
            }
        }
        None
    }

    fn nclx_of(meta: &Meta, id: u32) -> Option<Nclx> {
        meta.props_of(id).find_map(|p| match *p {
            Prop::Nclx {
                primaries,
                transfer,
                matrix,
                full_range,
            } => Some(Nclx {
                primaries,
                transfer,
                matrix,
                full_range,
            }),
            _ => None,
        })
    }

    pub(super) fn decode(data: &[u8], meta: &Meta) -> Result<Decoded, ConvertError> {
        let primary = meta.primary;
        // Boyut, çözmeden önce `ispe`'den denetlenir (16 bit RGBA'ya göre).
        if let Some((w, h)) = meta.props_of(primary).find_map(|p| match *p {
            Prop::Size { w, h } => Some((w, h)),
            _ => None,
        }) {
            check_size(u64::from(w), u64::from(h))?;
        }
        let nclx = colour(meta, primary);
        let mut img = decode_item(data, meta, primary, nclx)?;
        if let Some(alpha_id) = alpha_item(meta, primary) {
            let alpha = decode_item(data, meta, alpha_id, nclx_of(meta, alpha_id))?;
            let premultiplied = meta.refs_from(b"prem", primary).contains(&alpha_id);
            img = attach_alpha(img, &alpha, premultiplied)?;
        }
        img = transform(img, meta, primary);

        let hdr = nclx.and_then(|n| {
            Transfer::from_cicp(n.transfer).map(|transfer| Hdr {
                transfer,
                primaries: n.primaries,
            })
        });
        if let Some(hdr) = hdr {
            return Ok(Decoded {
                image: tonemap::to_sdr(img, &hdr),
                icc: None,
            });
        }
        // SDR: ICC profili varsa o, yoksa nclx ana renkleri (raster sRGB'ye çevirir).
        let icc = meta
            .props_of(primary)
            .find_map(|p| match *p {
                Prop::Icc(b) => Some(b.to_vec()),
                _ => None,
            })
            .or_else(|| {
                nclx.and_then(|n| color::cicp_profile(n.primaries))
                    .and_then(|p| p.encode().ok())
            });
        Ok(Decoded { image: img, icc })
    }

    fn decode_item(
        data: &[u8],
        meta: &Meta,
        id: u32,
        nclx: Option<Nclx>,
    ) -> Result<DynamicImage, ConvertError> {
        match &meta.kind(id).ok_or(ConvertError::Decode)? {
            b"hvc1" => decode_hevc(data, meta, id, nclx),
            b"grid" => decode_grid(data, meta, id, nclx),
            _ => Err(ConvertError::Decode),
        }
    }

    /// Karolar satır satır, her satırın karoları paralel çözülür (bellekte en çok bir satır
    /// çözülmüş karo bulunur).
    fn decode_grid(
        data: &[u8],
        meta: &Meta,
        id: u32,
        nclx: Option<Nclx>,
    ) -> Result<DynamicImage, ConvertError> {
        let (rows, cols, out_w, out_h) = grid_layout(data, meta, id)?;
        let tiles = meta.refs_from(b"dimg", id);
        if tiles.len() != (rows * cols) as usize || tiles.len() > avif::GRID_MAX_TILES {
            return Err(ConvertError::Decode);
        }
        if tiles.iter().any(|&t| meta.kind(t) != Some(*b"hvc1")) {
            return Err(ConvertError::Decode);
        }
        // Karoların kendi nclx'i yoksa ızgaranınki geçerlidir.
        let tile_nclx = |t: u32| nclx_of(meta, t).or(nclx);
        let first = decode_hevc(data, meta, tiles[0], tile_nclx(tiles[0]))?;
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
        for (r, row) in tiles.chunks(cols as usize).enumerate() {
            let decoded: Vec<_> = row
                .par_iter()
                .enumerate()
                .filter(|&(c, _)| r > 0 || c > 0)
                .map(|(c, &t)| decode_hevc(data, meta, t, tile_nclx(t)).map(|img| (c, img)))
                .collect::<Result<_, _>>()?;
            for (c, tile) in decoded {
                if tile.width() != tw || tile.height() != th {
                    return Err(ConvertError::Decode);
                }
                paste(&mut canvas, &tile, c as u32 * tw, r as u32 * th)?;
            }
        }
        Ok(if (cw, ch) == (out_w, out_h) {
            canvas
        } else {
            canvas.crop_imm(0, 0, out_w, out_h)
        })
    }

    /// Tek bir HEVC parçasını çözer: `hvcC`'deki parametre kümeleri + öğe verisi, Annex B
    /// biçiminde (başlangıç kodlarıyla) çözücüye verilir.
    fn decode_hevc(
        data: &[u8],
        meta: &Meta,
        id: u32,
        nclx: Option<Nclx>,
    ) -> Result<DynamicImage, ConvertError> {
        let hvcc = meta
            .props_of(id)
            .find_map(|p| match *p {
                Prop::HvcC(c) => Some(c),
                _ => None,
            })
            .ok_or(ConvertError::Decode)?;
        let item = meta.item_data(data, id).ok_or(ConvertError::Decode)?;
        let stream = annex_b(hvcc, &item).ok_or(ConvertError::Decode)?;
        drop(item);
        let opts = DecodeOptions::new().with_max_pixels(MAX_ALLOC / 8);
        let frame = decode_picture(&stream, opts).map_err(|_| ConvertError::Decode)?;
        to_image(&frame, nclx)
    }

    /// `hvcC` parametre kümeleri ve uzunluk önekli NAL birimleri → Annex B.
    pub(super) fn annex_b(hvcc: &[u8], item: &[u8]) -> Option<Vec<u8>> {
        const START: [u8; 4] = [0, 0, 0, 1];
        let len_size = usize::from(hvcc.get(21)? & 3) + 1;
        let mut out = Vec::with_capacity(item.len() + 256);
        let mut r = crate::isobmff::Reader::new(hvcc.get(22..)?);
        for _ in 0..r.u8()? {
            r.u8()?;
            for _ in 0..r.u16()? {
                let n = usize::from(r.u16()?);
                out.extend_from_slice(&START);
                out.extend_from_slice(r.bytes(n)?);
            }
        }
        let mut i = 0;
        while i < item.len() {
            let n = item.get(i..i + len_size)?;
            let n = n.iter().fold(0usize, |a, &b| (a << 8) | usize::from(b));
            i += len_size;
            out.extend_from_slice(&START);
            out.extend_from_slice(item.get(i..i.checked_add(n)?)?);
            i += n;
        }
        Some(out)
    }

    /// YCbCr → 16 bit RGB (gri resimde 16 bit gri). Formül libheif'in kayan noktalı yoluyla
    /// aynıdır (renklilik en yakın komşuyla büyütülür, 8 bit yol `zune-heic` ile tutarlı), ama
    /// sonuç ara yuvarlama olmadan doğrudan 16 bite ölçeklenir.
    fn to_image(f: &Frame, nclx: Option<Nclx>) -> Result<DynamicImage, ConvertError> {
        let (w, h) = (f.widths[0] as usize, f.heights[0] as usize);
        let [bd, bdc] = f.bit_depth.map(u32::from);
        if w == 0 || h == 0 || !(8..=16).contains(&bd) || !(8..=16).contains(&bdc) {
            return Err(ConvertError::Decode);
        }
        let y_max = ((1u32 << bd) - 1) as f32;
        let y_scale = 65535.0 / y_max;
        let (matrix, full, primaries) = match nclx {
            Some(n) => (n.matrix, n.full_range, n.primaries),
            None => (u16::from(f.matrix_coeffs), f.full_range, 2),
        };
        if f.planes[0].len() < w * h {
            return Err(ConvertError::Decode);
        }
        let ws = u32::try_from(w).map_err(|_| ConvertError::Decode)?;
        let hs = u32::try_from(h).map_err(|_| ConvertError::Decode)?;
        let luma = &f.planes[0];
        // Sınırlı aralıkta libheif'in katsayıları (16 ve 1,1689 / 1,1429), bit derinliğine göre.
        let y_off = if full {
            0.0
        } else {
            (16u32 << (bd - 8)) as f32
        };
        let (ys, cs) = if full { (1.0, 1.0) } else { (1.1689, 1.1429) };
        if f.chroma_format == 0 {
            // Tek renkli resimde libheif (ve 8 bit yoldaki zune-heic) aralık genişletmez;
            // parlaklık olduğu gibi alınır.
            let mut out = ImageBuffer::<Luma<u16>, Vec<u16>>::new(ws, hs);
            out.par_chunks_mut(w).enumerate().for_each(|(yy, line)| {
                for (x, o) in line.iter_mut().enumerate() {
                    let v = f32::from(luma[yy * w + x]);
                    *o = (v.clamp(0.0, y_max) * y_scale + 0.5) as u16;
                }
            });
            return Ok(DynamicImage::ImageLuma16(out));
        }
        let (sx, sy) = match f.chroma_format {
            1 => (1, 1),
            2 => (1, 0),
            3 => (0, 0),
            _ => return Err(ConvertError::Decode),
        };
        let cw = f.widths[1] as usize;
        let ch = f.heights[1] as usize;
        if cw < (w + sx) >> sx
            || ch < (h + sy) >> sy
            || f.planes[1].len() < cw * ch
            || f.planes[2].len() < cw * ch
        {
            return Err(ConvertError::Decode);
        }
        let (cb, cr) = (&f.planes[1], &f.planes[2]);
        // Renklilik, parlaklıkla aynı ölçeğe getirilir (bit derinlikleri farklı olabilir).
        let c_half = (1u32 << (bdc - 1)) as f32;
        let c_to_y = y_max / ((1u32 << bdc) - 1) as f32;
        let conv = Conversion::new(matrix, primaries);
        let mut out = ImageBuffer::<Rgb<u16>, Vec<u16>>::new(ws, hs);
        out.par_chunks_mut(w * 3)
            .enumerate()
            .for_each(|(yy, line)| {
                let crow = (yy >> sy) * cw;
                for (x, o) in line.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let yv = (f32::from(luma[yy * w + x]) - y_off) * ys;
                    let ci = crow + (x >> sx);
                    let u = (f32::from(cb[ci]) - c_half) * cs * c_to_y;
                    let v = (f32::from(cr[ci]) - c_half) * cs * c_to_y;
                    let rgb = conv.rgb(yv, u, v, y_max);
                    for (d, s) in o.iter_mut().zip(rgb) {
                        *d = (s.clamp(0.0, y_max) * y_scale + 0.5) as u16;
                    }
                }
            });
        Ok(DynamicImage::ImageRgb16(out))
    }

    /// libheif'in YCbCr → RGB katsayıları (`zune-heic` `colour.rs` ile aynı kaynaktan).
    enum Conversion {
        Matrix {
            r_cr: f32,
            g_cb: f32,
            g_cr: f32,
            b_cb: f32,
        },
        /// matrix_coefficients = 0: düzlemler G, B, R.
        Identity,
        /// matrix_coefficients = 8.
        YCgCo,
    }

    impl Conversion {
        fn new(matrix: u16, primaries: u16) -> Self {
            match matrix {
                0 => Conversion::Identity,
                8 => Conversion::YCgCo,
                m => {
                    let (r_cr, g_cb, g_cr, b_cb) = match kr_kb(m, primaries) {
                        Some((kr, kb)) => (
                            2.0 * (-kr + 1.0),
                            2.0 * kb * (-kb + 1.0) / (kb + kr - 1.0),
                            2.0 * kr * (-kr + 1.0) / (kb + kr - 1.0),
                            2.0 * (-kb + 1.0),
                        ),
                        // Belirtilmemiş: BT.601 (libheif'in varsayılanı).
                        None => (1.402, -0.344_136, -0.714_136, 1.772),
                    };
                    Conversion::Matrix {
                        r_cr,
                        g_cb,
                        g_cr,
                        b_cb,
                    }
                }
            }
        }

        /// `u`, `v` merkezlenmiş (−yarım … +yarım), hepsi parlaklık ölçeğinde.
        #[inline]
        fn rgb(&self, y: f32, u: f32, v: f32, max: f32) -> [f32; 3] {
            match *self {
                Conversion::Matrix {
                    r_cr,
                    g_cb,
                    g_cr,
                    b_cb,
                } => [y + r_cr * v, y + g_cb * u + g_cr * v, y + b_cb * u],
                // Özdeşlikte düzlemler G, B, R'dir; u ve v merkezden geri alınır.
                Conversion::Identity => {
                    let half = (max + 1.0) / 2.0;
                    [v + half, y, u + half]
                }
                Conversion::YCgCo => {
                    let t = y - u;
                    [t + v, y + u, t - v]
                }
            }
        }
    }

    /// libheif `get_Kr_Kb`.
    fn kr_kb(matrix: u16, primaries: u16) -> Option<(f32, f32)> {
        let (kr, kb): (f32, f32) = match matrix {
            12 | 13 => {
                let [(rx, ry), (gx, gy), (bx, by), (wx, wy)] = match primaries {
                    1 => [(0.64, 0.33), (0.30, 0.60), (0.15, 0.06), (0.3127, 0.3290)],
                    9 => [
                        (0.708, 0.292),
                        (0.170, 0.797),
                        (0.131, 0.046),
                        (0.3127, 0.3290),
                    ],
                    11 => [
                        (0.680, 0.320),
                        (0.265, 0.690),
                        (0.150, 0.060),
                        (0.314, 0.351),
                    ],
                    12 => [
                        (0.680, 0.320),
                        (0.265, 0.690),
                        (0.150, 0.060),
                        (0.3127, 0.3290),
                    ],
                    _ => return None,
                };
                let (zr, zg, zb, zw) = (
                    1.0 - (rx + ry),
                    1.0 - (gx + gy),
                    1.0 - (bx + by),
                    1.0 - (wx + wy),
                );
                let denom = wy
                    * (rx * (gy * zb - by * zg)
                        + gx * (by * zr - ry * zb)
                        + bx * (ry * zg - gy * zr));
                if denom == 0.0 {
                    return None;
                }
                let kr = (ry
                    * (wx * (gy * zb - by * zg)
                        + wy * (bx * zg - gx * zb)
                        + zw * (gx * by - bx * gy)))
                    / denom;
                let kb = (by
                    * (wx * (ry * zg - gy * zr)
                        + wy * (gx * zr - rx * zg)
                        + zw * (rx * gy - gx * ry)))
                    / denom;
                (kr, kb)
            }
            1 => (0.2126, 0.0722),
            4 => (0.30, 0.11),
            5 | 6 => (0.299, 0.114),
            7 => (0.212, 0.087),
            9 | 10 => (0.2627, 0.0593),
            _ => return None,
        };
        (kr != 0.0 || kb != 0.0).then_some((kr, kb))
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    fn colr(primaries: u16) -> Vec<u8> {
        let mut b = b"nclx".to_vec();
        b.extend_from_slice(&primaries.to_be_bytes());
        b.extend_from_slice(&[0, 13, 0, 6, 0x80]);
        bx(b"colr", &b)
    }

    fn file(meta_body: &[u8]) -> Vec<u8> {
        let mut f = bx(b"ftyp", b"heic\0\0\0\0mif1heic");
        f.extend(bx(b"meta", meta_body));
        // mdat içindeki rastgele baytlar sayılmaz.
        f.extend(bx(b"mdat", &colr(9)));
        f
    }

    #[test]
    fn p3_nclx_is_recognised() {
        let f = file(&[colr(12), colr(12)].concat());
        assert!(nclx_profile(&f).is_some());
    }

    #[test]
    fn srgb_mixed_or_missing_nclx_is_ignored() {
        assert!(nclx_profile(&file(&colr(1))).is_none());
        assert!(nclx_profile(&file(&[colr(12), colr(1)].concat())).is_none());
        assert!(nclx_profile(&file(b"")).is_none());
        assert!(nclx_profile(b"").is_none());
    }

    #[test]
    fn malformed_boxes_do_not_panic() {
        let mut f = file(&colr(12));
        f.truncate(f.len() - 20);
        let _ = nclx_profile(&f);
        let _ = nclx_profile(&[0, 0, 0, 1, b'm', b'e', b't', b'a']);
        let _ = nclx_profile(&[0xff; 64]);
        // Kutu sonunda yarım kalmış colr.
        let mut g = bx(b"ftyp", b"heic");
        g.extend(bx(b"meta", b"colrnclx\0"));
        assert!(nclx_profile(&g).is_none());
    }
}
