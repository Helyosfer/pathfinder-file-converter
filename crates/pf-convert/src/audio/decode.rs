//! Ses çözme (symphonia): kaynağı parça parça 32 bitlik serpiştirilmiş örneklere çevirir.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use symphonia::core::audio::Position;
use symphonia::core::codecs::audio::well_known::*;
use symphonia::core::codecs::audio::{AudioCodecId, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, Track, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

use super::mp4_edit;
use super::tags::{self, Tags};
use crate::ConvertError;

/// Arka arkaya bu kadar paket çözülemezse dosya bozuk sayılır. Tek tük bozuk paketler
/// (çizik CD kopyası, yarım indirilmiş MP3) atlanır.
const MAX_BAD_PACKETS_IN_A_ROW: u32 = 200;

pub(crate) struct Info {
    pub rate: u32,
    pub channels: usize,
    pub layout: Option<Position>,
    /// Kayıpsız kaynakta örnek derinliği (16, 24 …); kayıplı kaynakta `None`.
    pub lossless_bits: Option<u32>,
    /// Kaynak kayan noktalı PCM (32/64 bit float WAV).
    pub float: bool,
    pub total_frames: Option<u64>,
    /// Dosyadaki ses parçaları; yalnız biri çözülür.
    pub tracks: usize,
    pub tags: Tags,
}

pub(crate) struct Input {
    pub info: Info,
    /// Dosyada okunan bölümün arkasına eklenmiş başka bir kayıt var.
    pub more: bool,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    buf: Vec<i32>,
    /// İlk parça, biçimi öğrenmek için önceden çözüldü ve henüz verilmedi.
    pending: bool,
    frames_done: u64,
    /// Baştan atılacak kare sayısı (MP4 düzenleme listesi).
    skip: u64,
    /// Verilecek en çok kare; `None` ise sonuna dek.
    remaining: Option<u64>,
    /// Kaynakta okunan son konum ve dosya boyu: süresi bilinmeyen dosyada ilerleme.
    read_pos: Arc<AtomicU64>,
    file_len: u64,
}

impl Input {
    pub fn open(path: &Path) -> Result<Self, ConvertError> {
        let file = File::open(path).map_err(|e| ConvertError::from_read(&e))?;
        let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let read_pos = Arc::new(AtomicU64::new(0));
        let source = Tracked {
            file,
            len: file_len,
            pos: read_pos.clone(),
        };
        let mss = MediaSourceStream::new(Box::new(source), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let mut format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(map_err)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or(ConvertError::NoAudio)?;
        let track_id = track.id;
        let total_frames = track.num_frames;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or(ConvertError::NoAudio)?
            .clone();
        let decoder = codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|e| match e {
                SymError::Unsupported(_) => ConvertError::UnsupportedCodec,
                _ => ConvertError::Decode,
            })?;
        let tags = tags::read(&mut *format, track_id);
        let audio = |t: &&Track| t.track_type() == Some(TrackType::Audio);
        let tracks = format.tracks().iter().filter(audio).count();
        // Yalnızca AAC'de: ısınma örnekleri olan tek yaygın MP4 ses kodlaması. Başka bir
        // kodlamada (ALAC) liste zaten sesin tamamını gösterir.
        let edit = (format.format_info().short_name == "isomp4" && params.codec == CODEC_ID_AAC)
            .then(|| mp4_edit::read(path, track_id))
            .flatten();

        let mut input = Input {
            info: Info {
                rate: 0,
                channels: 0,
                layout: None,
                lossless_bits: is_lossless(params.codec)
                    .then_some(params.bits_per_sample)
                    .flatten(),
                float: is_float(params.codec),
                total_frames,
                tracks,
                tags,
            },
            more: false,
            format,
            decoder,
            track_id,
            buf: Vec::new(),
            pending: false,
            frames_done: 0,
            skip: 0,
            remaining: None,
            read_pos,
            file_len,
        };
        // Örnekleme hızı ve kanallar ilk çözülen parçadan alınır: kapsayıcıdaki bilgi eksik
        // ya da yanlış olabilir (HE-AAC'de SBR hızı ikiye katlar).
        if !input.fill()? {
            return Err(ConvertError::NoAudio);
        }
        input.pending = true;
        if let Some(edit) = edit {
            let (skip, play) = edit.frames(input.info.rate);
            input.skip = skip;
            input.remaining = play;
        }
        Ok(input)
    }

    /// Sonraki parça; ses bitince `None`.
    pub fn next(&mut self) -> Result<Option<&[i32]>, ConvertError> {
        let ch = self.info.channels.max(1);
        loop {
            if self.remaining == Some(0) {
                return Ok(None);
            }
            if self.pending {
                self.pending = false;
            } else if !self.fill()? {
                return Ok(None);
            }
            let frames = (self.buf.len() / ch) as u64;
            self.frames_done += frames;
            if self.skip > 0 {
                let n = self.skip.min(frames);
                self.buf.drain(..n as usize * ch);
                self.skip -= n;
            }
            if let Some(rem) = &mut self.remaining {
                let keep = (*rem).min((self.buf.len() / ch) as u64);
                self.buf.truncate(keep as usize * ch);
                *rem -= keep;
            }
            if !self.buf.is_empty() {
                return Ok(Some(&self.buf));
            }
        }
    }

    /// Tamamlanan oran: süre biliniyorsa çözülen karelerden, bilinmiyorsa okunan baytlardan.
    pub fn fraction_done(&self) -> Option<f32> {
        let f = match self.info.total_frames.filter(|&t| t > 0) {
            Some(total) => self.frames_done as f64 / total as f64,
            None if self.file_len > 0 => {
                self.read_pos.load(Ordering::Relaxed) as f64 / self.file_len as f64
            }
            None => return None,
        };
        Some(f.min(1.0) as f32)
    }

    /// Bir sonraki boş olmayan parçayı `buf`'a çözer. Ses bittiyse `false`.
    fn fill(&mut self) -> Result<bool, ConvertError> {
        let mut bad = 0u32;
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(false),
                // Kesik dosya: o ana kadar çözülen ses kullanılır.
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false)
                }
                // Biçimi değişen zincirli akış (ör. art arda eklenmiş OGG'ler): ilk bölümle
                // yetinilir.
                Err(SymError::ResetRequired) => {
                    self.more = true;
                    return Ok(false);
                }
                Err(_) => return Err(ConvertError::Decode),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(audio) => {
                    if audio.frames() == 0 {
                        continue;
                    }
                    let spec = audio.spec();
                    let rate = spec.rate();
                    let channels = spec.channels().count();
                    if channels == 0 || rate == 0 {
                        return Err(ConvertError::Decode);
                    }
                    if self.info.rate == 0 {
                        self.info.rate = rate;
                        self.info.channels = channels;
                        self.info.layout = self
                            .info
                            .tags
                            .channel_mask
                            .and_then(Position::from_bits)
                            .filter(|p| p.bits().count_ones() as usize == channels)
                            .or_else(|| super::layout_of(spec.channels()));
                    } else if rate != self.info.rate || channels != self.info.channels {
                        // Ortasında biçim değiştiren akış: kodlayıcı buna uyamaz.
                        return Err(ConvertError::Decode);
                    }
                    audio.copy_to_vec_interleaved(&mut self.buf);
                    return Ok(true);
                }
                Err(SymError::DecodeError(_)) => {
                    bad += 1;
                    if bad > MAX_BAD_PACKETS_IN_A_ROW {
                        return Err(ConvertError::Decode);
                    }
                }
                Err(SymError::Unsupported(_)) => return Err(ConvertError::UnsupportedCodec),
                Err(_) => return Err(ConvertError::Decode),
            }
        }
    }
}

/// symphonia'nın kodlayıcıları ve libopus.
fn codecs() -> &'static CodecRegistry {
    static REG: std::sync::OnceLock<CodecRegistry> = std::sync::OnceLock::new();
    REG.get_or_init(|| {
        let mut reg = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut reg);
        reg.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
        reg
    })
}

/// Okunan konumu dışarıya bildiren dosya.
struct Tracked {
    file: File,
    len: u64,
    pos: Arc<AtomicU64>,
}

impl Read for Tracked {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(buf)?;
        self.pos.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

impl Seek for Tracked {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let p = self.file.seek(to)?;
        self.pos.store(p, Ordering::Relaxed);
        Ok(p)
    }
}

impl MediaSource for Tracked {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

fn map_err(e: SymError) -> ConvertError {
    match e {
        SymError::IoError(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => {
            ConvertError::from_read(&e)
        }
        SymError::Unsupported(_) => ConvertError::UnsupportedCodec,
        _ => ConvertError::Decode,
    }
}

fn is_lossless(c: AudioCodecId) -> bool {
    [
        CODEC_ID_FLAC,
        CODEC_ID_ALAC,
        CODEC_ID_WAVPACK,
        CODEC_ID_PCM_S32LE,
        CODEC_ID_PCM_S32LE_PLANAR,
        CODEC_ID_PCM_S32BE,
        CODEC_ID_PCM_S32BE_PLANAR,
        CODEC_ID_PCM_S24LE,
        CODEC_ID_PCM_S24LE_PLANAR,
        CODEC_ID_PCM_S24BE,
        CODEC_ID_PCM_S24BE_PLANAR,
        CODEC_ID_PCM_S16LE,
        CODEC_ID_PCM_S16LE_PLANAR,
        CODEC_ID_PCM_S16BE,
        CODEC_ID_PCM_S16BE_PLANAR,
        CODEC_ID_PCM_S8,
        CODEC_ID_PCM_S8_PLANAR,
        CODEC_ID_PCM_U32LE,
        CODEC_ID_PCM_U32LE_PLANAR,
        CODEC_ID_PCM_U32BE,
        CODEC_ID_PCM_U32BE_PLANAR,
        CODEC_ID_PCM_U24LE,
        CODEC_ID_PCM_U24LE_PLANAR,
        CODEC_ID_PCM_U24BE,
        CODEC_ID_PCM_U24BE_PLANAR,
        CODEC_ID_PCM_U16LE,
        CODEC_ID_PCM_U16LE_PLANAR,
        CODEC_ID_PCM_U16BE,
        CODEC_ID_PCM_U16BE_PLANAR,
        CODEC_ID_PCM_U8,
        CODEC_ID_PCM_U8_PLANAR,
    ]
    .contains(&c)
}

fn is_float(c: AudioCodecId) -> bool {
    [
        CODEC_ID_PCM_F32LE,
        CODEC_ID_PCM_F32LE_PLANAR,
        CODEC_ID_PCM_F32BE,
        CODEC_ID_PCM_F32BE_PLANAR,
        CODEC_ID_PCM_F64LE,
        CODEC_ID_PCM_F64LE_PLANAR,
        CODEC_ID_PCM_F64BE,
        CODEC_ID_PCM_F64BE_PLANAR,
    ]
    .contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn progress_without_known_length_follows_bytes() {
        // Süresi bilinmeyen kaynak (symphonia çoğu biçimde tahmin eder; burada silinir).
        let mut input = Input::open(&fixture("tone.mp3")).unwrap();
        input.info.total_frames = None;
        let mut seen = vec![];
        while input.next().unwrap().is_some() {
            seen.push(input.fraction_done().unwrap());
        }
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
        assert!(seen[0] < 0.3 && *seen.last().unwrap() > 0.9, "{seen:?}");
    }

    #[test]
    fn known_length_progress_uses_frames() {
        let mut input = Input::open(&fixture("tone.mp3")).unwrap();
        assert!(input.info.total_frames.is_some());
        while input.next().unwrap().is_some() {}
        assert_eq!(input.fraction_done(), Some(1.0));
    }
}
