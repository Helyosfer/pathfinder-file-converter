//! WAV yazıcı. Kayıpsız kaynakta bit derinliği korunur, kayan noktalı kaynak 32 bit float
//! kalır, kayıplı kaynak 16 bit olur. Kanal düzeni (5.1 vb.) WAVE_FORMAT_EXTENSIBLE ile yazılır.

use std::io::{Seek, SeekFrom, Write};

use super::decode::Info;
use super::to_bits;
use crate::ConvertError;

const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;

pub(crate) struct Encoder<W: Write + Seek> {
    out: W,
    bits: u32,
    float: bool,
    /// `data` öbeğinin boyut alanının dosyadaki yeri.
    data_size_at: u64,
    data_len: u64,
    buf: Vec<u8>,
}

impl<W: Write + Seek> Encoder<W> {
    pub fn new(mut out: W, info: &Info) -> Result<Self, ConvertError> {
        let float = info.float;
        let bits = if float {
            32
        } else {
            match info.lossless_bits {
                Some(b) if b <= 8 => 8,
                Some(b) if b <= 16 => 16,
                Some(b) if b <= 24 => 24,
                Some(_) => 32,
                None => 16,
            }
        };
        let channels = u16::try_from(info.channels).map_err(|_| ConvertError::Encode)?;
        let block_align = channels * (bits as u16 / 8);
        let byte_rate = info.rate * u32::from(block_align);
        let mask = info
            .layout
            .map(|p| p.bits())
            .filter(|m| m.count_ones() as usize == info.channels && *m < (1 << 18))
            .map_or(0, |m| m as u32);
        let extensible = channels > 2 || bits > 16 || (mask != 0 && channels > 1 && mask != 3);

        let mut fmt = Vec::with_capacity(40);
        let tag = if extensible {
            EXTENSIBLE
        } else if float {
            FLOAT
        } else {
            PCM
        };
        fmt.extend_from_slice(&tag.to_le_bytes());
        fmt.extend_from_slice(&channels.to_le_bytes());
        fmt.extend_from_slice(&info.rate.to_le_bytes());
        fmt.extend_from_slice(&byte_rate.to_le_bytes());
        fmt.extend_from_slice(&block_align.to_le_bytes());
        fmt.extend_from_slice(&(bits as u16).to_le_bytes());
        if extensible {
            fmt.extend_from_slice(&22u16.to_le_bytes());
            fmt.extend_from_slice(&(bits as u16).to_le_bytes()); // geçerli bit sayısı
            fmt.extend_from_slice(&mask.to_le_bytes());
            fmt.extend_from_slice(&(if float { FLOAT } else { PCM }).to_le_bytes());
            fmt.extend_from_slice(&[
                0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
            ]);
        }

        let mut head = Vec::with_capacity(64);
        head.extend_from_slice(b"RIFF\0\0\0\0WAVEfmt ");
        head.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
        head.extend_from_slice(&fmt);
        head.extend_from_slice(b"data\0\0\0\0");
        out.write_all(&head)
            .map_err(|e| ConvertError::from_write(&e))?;
        Ok(Encoder {
            out,
            bits,
            float,
            data_size_at: head.len() as u64 - 4,
            data_len: 0,
            buf: Vec::new(),
        })
    }
}

impl<W: Write + Seek> super::Encoder for Encoder<W> {
    fn write(&mut self, samples: &[i32]) -> Result<(), ConvertError> {
        self.buf.clear();
        if self.float {
            for &s in samples {
                self.buf.extend_from_slice(&super::to_f32(s).to_le_bytes());
            }
        } else {
            match self.bits {
                // 8 bitlik WAV işaretsizdir.
                8 => self
                    .buf
                    .extend(samples.iter().map(|&s| (to_bits(s, 8) + 128) as u8)),
                16 => {
                    for &s in samples {
                        self.buf
                            .extend_from_slice(&(to_bits(s, 16) as i16).to_le_bytes());
                    }
                }
                24 => {
                    for &s in samples {
                        self.buf
                            .extend_from_slice(&to_bits(s, 24).to_le_bytes()[..3]);
                    }
                }
                _ => {
                    for &s in samples {
                        self.buf.extend_from_slice(&s.to_le_bytes());
                    }
                }
            }
        }
        self.data_len += self.buf.len() as u64;
        // RIFF boyut alanı 32 bit: 4 GiB'ı aşan WAV yazılamaz.
        if self.data_len + self.data_size_at + 4 > u64::from(u32::MAX) {
            return Err(ConvertError::TooLarge);
        }
        self.out
            .write_all(&self.buf)
            .map_err(|e| ConvertError::from_write(&e))
    }

    fn finish(mut self: Box<Self>) -> Result<(), ConvertError> {
        let w = |out: &mut W, at: u64, v: u32| -> std::io::Result<()> {
            out.seek(SeekFrom::Start(at))?;
            out.write_all(&v.to_le_bytes())
        };
        let mut riff = self.data_size_at + 4 + self.data_len - 8;
        if self.data_len % 2 == 1 {
            // Öbekler çift uzunlukta olmalı.
            self.out
                .write_all(&[0])
                .map_err(|e| ConvertError::from_write(&e))?;
            riff += 1;
        }
        (|| {
            w(&mut self.out, 4, riff as u32)?;
            w(&mut self.out, self.data_size_at, self.data_len as u32)?;
            self.out.seek(SeekFrom::End(0))?;
            self.out.flush()
        })()
        .map_err(|e| ConvertError::from_write(&e))
    }
}
