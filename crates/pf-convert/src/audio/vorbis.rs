//! OGG Vorbis yazıcı (libvorbis'in aoTuV sürümü). Kalite 5 (~160 kbit/s stereo).
//! Vorbis'in kanal sırası WAV'dan farklıdır (5.1: FL C FR RL RR LFE); kaynak düzeni bu sıraya
//! çevrilir, Vorbis'te karşılığı olmayan düzenler stereoya indirilir.

use std::io::Write;
use std::num::{NonZeroU32, NonZeroU8};

use symphonia::core::audio::Position;
use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoder, VorbisEncoderBuilder};

use super::decode::Info;
use super::{tags, to_f32, Mix};
use crate::ConvertError;

/// Bir çağrıda kodlayıcıya verilen en çok örnek (kanal başına); libvorbis'in önerdiği
/// boyutların üstünde kalmamak için.
const BLOCK: usize = 4096;

pub(crate) struct Encoder<W: Write> {
    enc: VorbisEncoder<W>,
    mix: Mix,
    planes: Vec<Vec<f32>>,
}

impl<W: Write> Encoder<W> {
    pub fn new(out: W, info: &Info) -> Result<Self, ConvertError> {
        let mix = if info.channels <= 2 {
            Mix::same(info.channels)
        } else {
            match vorbis_order(info.channels, info.layout) {
                Some(order) => Mix::reorder(info.channels, order),
                None => Mix::stereo(info.channels, info.layout),
            }
        };
        let channels = mix.out_channels();
        let e = |_| ConvertError::Encode;
        let mut b = VorbisEncoderBuilder::new(
            NonZeroU32::new(info.rate).ok_or(ConvertError::Encode)?,
            NonZeroU8::new(channels as u8).ok_or(ConvertError::Encode)?,
            out,
        )
        .map_err(e)?;
        b.bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr {
            target_quality: 0.5,
        });
        b.comment_tags(info.tags.vorbis_comments()).map_err(e)?;
        if let Some(cover) = &info.tags.cover {
            b.comment_tag(
                "METADATA_BLOCK_PICTURE",
                tags::base64(&tags::flac_picture(cover)),
            )
            .map_err(e)?;
        }
        let enc = b.build().map_err(|err| match err {
            vorbis_rs::VorbisError::Io(io) => ConvertError::from_write(&io),
            _ => ConvertError::Encode,
        })?;
        Ok(Encoder {
            enc,
            mix,
            planes: vec![Vec::with_capacity(BLOCK); channels],
        })
    }
}

impl<W: Write> super::Encoder for Encoder<W> {
    fn merges_channels(&self) -> bool {
        self.mix.merges()
    }

    fn write(&mut self, samples: &[i32]) -> Result<(), ConvertError> {
        let ch = self.mix.out_channels();
        let mixed = self.mix.apply(samples);
        for chunk in mixed.chunks(BLOCK * ch) {
            for p in &mut self.planes {
                p.clear();
            }
            for frame in chunk.chunks_exact(ch) {
                for (p, &s) in self.planes.iter_mut().zip(frame) {
                    p.push(to_f32(s));
                }
            }
            self.enc.encode_audio_block(&self.planes).map_err(map_err)?;
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<(), ConvertError> {
        let mut out = self.enc.finish().map_err(map_err)?;
        out.flush().map_err(|e| ConvertError::from_write(&e))
    }
}

fn map_err(e: vorbis_rs::VorbisError) -> ConvertError {
    match e {
        vorbis_rs::VorbisError::Io(io) => ConvertError::from_write(&io),
        _ => ConvertError::Encode,
    }
}

/// Vorbis I belirtimi 4.3.9'daki kanal sırası. Her çıkış yuvası için kaynaktaki kanal
/// sırası; düzen eşleşmezse `None`.
fn vorbis_order(channels: usize, layout: Option<Position>) -> Option<Vec<usize>> {
    const FL: Position = Position::FRONT_LEFT;
    const FR: Position = Position::FRONT_RIGHT;
    const FC: Position = Position::FRONT_CENTER;
    const LFE: Position = Position::LFE1;
    const RL: Position = Position::REAR_LEFT;
    const RR: Position = Position::REAR_RIGHT;
    const RC: Position = Position::REAR_CENTER;
    const SL: Position = Position::SIDE_LEFT;
    const SR: Position = Position::SIDE_RIGHT;
    let back_l = RL.union(SL);
    let back_r = RR.union(SR);
    let slots: Vec<Position> = match channels {
        3 => vec![FL, FC, FR],
        4 => vec![FL, FR, back_l, back_r],
        5 => vec![FL, FC, FR, back_l, back_r],
        6 => vec![FL, FC, FR, back_l, back_r, LFE],
        7 => vec![FL, FC, FR, SL, SR, RC, LFE],
        8 => vec![FL, FC, FR, SL, SR, RL, RR, LFE],
        _ => return None,
    };
    let layout = layout?;
    if layout.bits().count_ones() as usize != channels {
        return None;
    }
    // Kaynakta kanallar konum bitlerinin sırasıyla gelir.
    let src: Vec<Position> = layout.iter().collect();
    let mut order = Vec::with_capacity(channels);
    for slot in slots {
        let i = src.iter().position(|p| slot.contains(*p))?;
        if order.contains(&i) {
            return None;
        }
        order.push(i);
    }
    Some(order)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_one_is_reordered_for_vorbis() {
        let wav_5_1 = Position::FRONT_LEFT
            | Position::FRONT_RIGHT
            | Position::FRONT_CENTER
            | Position::LFE1
            | Position::SIDE_LEFT
            | Position::SIDE_RIGHT;
        // Kaynak: FL FR FC LFE SL SR → Vorbis: FL FC FR SL SR LFE.
        assert_eq!(vorbis_order(6, Some(wav_5_1)), Some(vec![0, 2, 1, 4, 5, 3]));
    }

    #[test]
    fn unknown_layout_is_not_reordered() {
        assert_eq!(vorbis_order(6, None), None);
        assert_eq!(vorbis_order(9, None), None);
        let odd = Position::FRONT_LEFT | Position::FRONT_RIGHT | Position::TOP_CENTER;
        assert_eq!(vorbis_order(3, Some(odd)), None);
    }
}
