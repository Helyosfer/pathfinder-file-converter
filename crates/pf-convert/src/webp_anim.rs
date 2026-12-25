//! Hareketli GIF'ten hareketli WebP. libwebp bütün kareleri bir arada ister: sığmayacak kadar uzun GIF'te
//! yalnız ilk kare alınır (sonuç bunu söyler).

use std::io::Cursor;
use std::time::Duration;

use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, RgbaImage};
use webp::{AnimEncoder, AnimFrame, WebPConfig};

use crate::motion::Gif;
use crate::raster::MAX_ALLOC;
use crate::{Control, ConvertError};

/// Kodlayıcının piksel başına belleği: bizdeki RGBA, onun kopyası ve ara düzlemleri.
const BYTES_PER_PIXEL: u64 = 10;

pub(crate) fn fits(gif: &Gif) -> bool {
    let frame = u64::from(gif.width) * u64::from(gif.height);
    // İki tuval (önceki ve şimdiki) dosyanın başındaki boydan ayrılır.
    let all = frame.saturating_mul(gif.frames as u64 + 2);
    all.saturating_mul(BYTES_PER_PIXEL) <= MAX_ALLOC && gif.width.max(gif.height) <= 16383
}

/// WebP ve GIF'in bütün karelerinin okunup okunmadığı.
pub(crate) fn from_gif(
    data: &[u8],
    gif: &Gif,
    quality: f32,
    ctl: &Control<'_>,
) -> Result<(Vec<u8>, bool), ConvertError> {
    let decoder = GifDecoder::new(Cursor::new(data)).map_err(|_| ConvertError::Decode)?;
    let mut frames: Vec<(RgbaImage, u32)> = Vec::new();
    let mut end = 0;
    let mut whole = true;
    for frame in decoder.into_frames().take(gif.frames) {
        ctl.check()?;
        let Ok(frame) = frame else {
            whole = false;
            break;
        };
        let (n, d) = frame.delay().numer_denom_ms();
        let ms = n / d.max(1);
        frames.push((frame.into_buffer(), end));
        // Tarayıcılar gibi: 20 ms'den kısa süre 100 ms sayılır.
        end += if ms < 20 { 100 } else { ms.min(60_000) };
        (ctl.progress)(0.05 + 0.35 * (frames.len() as f32 / gif.frames as f32).min(1.0));
    }
    let count = frames.len() as u32;
    let Some((last, start)) = frames.last() else {
        return Err(ConvertError::Decode);
    };
    let (w, h) = last.dimensions();
    let mut config = WebPConfig::new().map_err(|()| ConvertError::Encode)?;
    config.quality = quality;
    let mut enc = AnimEncoder::new(w, h, &config);
    // GIF yinelemeleri, WebP bütün oynatmaları sayar; 0 ikisinde de sonsuz.
    enc.set_loop_count(gif.repeat.map_or(1, |n| match n {
        0 => 0,
        n => i32::from(n) + 1,
    }));
    for (image, at) in &frames {
        enc.add_frame(AnimFrame::from_rgba(image, w, h, *at as i32));
    }
    // Son karenin süresi verilemez, kodlayıcı ortalamayı kullanır. Aynı kare bir kez daha, bitiş tam tutacak
    // anda eklenir; özdeş kare yer tutmaz, yalnız öncekinin süresini uzatır.
    let again = end - end / (count + 1);
    if again > *start {
        enc.add_frame(AnimFrame::from_rgba(last, w, h, again as i32));
    }
    ctl.check()?;
    let megapixels = u64::from(w) * u64::from(h) * u64::from(count) / 1_000_000;
    let limit = Duration::from_secs(120 + 20 * megapixels);
    let out = ctl
        .keep_alive(0.4, limit, || enc.try_encode())
        .map_err(|_| ConvertError::Encode)?;
    Ok((out.to_vec(), whole))
}
