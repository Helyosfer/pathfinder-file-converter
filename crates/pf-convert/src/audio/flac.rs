//! FLAC yazıcı: Xiph'in başvuru kütüphanesi libFLAC (`libflac-sys`, kaynağı pakette).
//! Sıkıştırma düzeyi 5 (`flac` komutunun varsayılanı). Doğrulama kipi açık: libFLAC her
//! kareyi yazarken geri çözüp kaynakla karşılaştırır, uyuşmazlıkta dönüşüm hata verir.
//!
//! Kareler kodlandıkça dosyaya yazılır; libFLAC sonda STREAMINFO'yu (toplam örnek, MD5)
//! başa dönerek günceller.

use std::ffi::{c_void, CString};
use std::io::{self, Seek, SeekFrom, Write};
use std::ptr;

use libflac_sys as ffi;

use super::decode::Info;
use super::{to_bits, Mix};
use crate::ConvertError;

/// FLAC'ın kanal sayısına göre varsayılan düzeni (WAVE kanal maskesi olarak).
const DEFAULT_MASKS: [u64; 9] = [0, 0x4, 0x3, 0x7, 0x33, 0x37, 0x3F, 0x70F, 0x63F];

/// Sonradan etiket düzenleyen programlar dosyayı baştan yazmasın diye bırakılan boşluk
/// (`flac` komutu da 8 KiB bırakır).
const PADDING: u32 = 8192;

struct Sink<W> {
    out: W,
    err: Option<io::Error>,
}

pub(crate) struct Encoder<W: Write + Seek> {
    enc: *mut ffi::FLAC__StreamEncoder,
    /// libFLAC geri çağrıları bu adresi kullanır; kutu taşınsa da adres sabit kalır.
    sink: Box<Sink<W>>,
    /// Üst veri blokları kodlayıcı bitene dek yaşamalı (libFLAC belgesi).
    metadata: Vec<*mut ffi::FLAC__StreamMetadata>,
    mix: Mix,
    bits: u32,
    channels: usize,
    buf: Vec<i32>,
}

impl<W: Write + Seek> Encoder<W> {
    pub fn new(out: W, info: &Info) -> Result<Self, ConvertError> {
        let bits = match info.lossless_bits {
            _ if info.float => 24,
            Some(b) => b.clamp(4, 32),
            None => 16,
        };
        let mix = if info.channels <= 8 {
            Mix::same(info.channels)
        } else {
            Mix::stereo(info.channels, info.layout)
        };
        let channels = mix.out_channels();

        let enc = unsafe { ffi::FLAC__stream_encoder_new() };
        if enc.is_null() {
            return Err(ConvertError::Encode);
        }
        let mut this = Encoder {
            enc,
            sink: Box::new(Sink { out, err: None }),
            metadata: Vec::new(),
            mix,
            bits,
            channels,
            buf: Vec::new(),
        };

        let mut comments = info.tags.vorbis_comments();
        let mask = info.layout.map_or(0, |p| p.bits());
        if channels == info.channels
            && channels > 2
            && mask.count_ones() as usize == channels
            && mask != DEFAULT_MASKS[channels]
        {
            comments.push(("WAVEFORMATEXTENSIBLE_CHANNEL_MASK", format!("0x{mask:04X}")));
        }
        this.metadata.push(vorbis_comment(&comments)?);
        if let Some(cover) = &info.tags.cover {
            this.metadata.push(picture(cover)?);
        }
        let padding = unsafe { ffi::FLAC__metadata_object_new(ffi::FLAC__METADATA_TYPE_PADDING) };
        if padding.is_null() {
            return Err(ConvertError::Encode);
        }
        unsafe { (*padding).length = PADDING };
        this.metadata.push(padding);

        let ok = unsafe {
            ffi::FLAC__stream_encoder_set_verify(enc, 1) != 0
                && ffi::FLAC__stream_encoder_set_channels(enc, channels as u32) != 0
                && ffi::FLAC__stream_encoder_set_bits_per_sample(enc, bits) != 0
                && ffi::FLAC__stream_encoder_set_sample_rate(enc, info.rate) != 0
                && ffi::FLAC__stream_encoder_set_compression_level(enc, 5) != 0
                && ffi::FLAC__stream_encoder_set_metadata(
                    enc,
                    this.metadata.as_mut_ptr(),
                    this.metadata.len() as u32,
                ) != 0
        };
        if !ok {
            return Err(ConvertError::Encode);
        }
        if let Some(total) = info.total_frames {
            unsafe { ffi::FLAC__stream_encoder_set_total_samples_estimate(enc, total) };
        }
        let status = unsafe {
            ffi::FLAC__stream_encoder_init_stream(
                enc,
                Some(write_cb::<W>),
                Some(seek_cb::<W>),
                Some(tell_cb::<W>),
                None,
                ptr::addr_of_mut!(*this.sink).cast::<c_void>(),
            )
        };
        if status != ffi::FLAC__STREAM_ENCODER_INIT_STATUS_OK {
            return Err(this.error());
        }
        Ok(this)
    }

    /// Başarısız bir libFLAC çağrısından sonra hatanın türü.
    fn error(&mut self) -> ConvertError {
        if let Some(e) = self.sink.err.take() {
            return ConvertError::from_write(&e);
        }
        ConvertError::Encode
    }
}

impl<W: Write + Seek> super::Encoder for Encoder<W> {
    fn merges_channels(&self) -> bool {
        self.mix.merges()
    }

    fn write(&mut self, samples: &[i32]) -> Result<(), ConvertError> {
        let bits = self.bits;
        let mixed = self.mix.apply(samples);
        self.buf.clear();
        self.buf.extend(mixed.iter().map(|&s| to_bits(s, bits)));
        let frames = (self.buf.len() / self.channels) as u32;
        let ok = unsafe {
            ffi::FLAC__stream_encoder_process_interleaved(self.enc, self.buf.as_ptr(), frames)
        };
        if ok == 0 {
            return Err(self.error());
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<(), ConvertError> {
        let ok = unsafe { ffi::FLAC__stream_encoder_finish(self.enc) };
        if ok == 0 {
            return Err(self.error());
        }
        let sink = &mut *self.sink;
        (|| {
            sink.out.seek(SeekFrom::End(0))?;
            sink.out.flush()
        })()
        .map_err(|e| ConvertError::from_write(&e))
    }
}

impl<W: Write + Seek> Drop for Encoder<W> {
    fn drop(&mut self) {
        unsafe {
            // `delete` bitmemiş kodlayıcıyı önce bitirir; bu, geri çağrılarla hâlâ yaşayan
            // `sink`e yazar. Yarım kalan geçici dosya zaten silinir.
            ffi::FLAC__stream_encoder_delete(self.enc);
            for m in self.metadata.drain(..) {
                ffi::FLAC__metadata_object_delete(m);
            }
        }
    }
}

fn vorbis_comment(
    comments: &[(&str, String)],
) -> Result<*mut ffi::FLAC__StreamMetadata, ConvertError> {
    let obj = unsafe { ffi::FLAC__metadata_object_new(ffi::FLAC__METADATA_TYPE_VORBIS_COMMENT) };
    if obj.is_null() {
        return Err(ConvertError::Encode);
    }
    for (k, v) in comments {
        // İçinde NUL baytı olan değer C dizgisi olamaz; o etiket atlanır.
        let (Ok(k), Ok(v)) = (CString::new(*k), CString::new(v.as_str())) else {
            continue;
        };
        unsafe {
            let mut entry: ffi::FLAC__StreamMetadata_VorbisComment_Entry = std::mem::zeroed();
            if ffi::FLAC__metadata_object_vorbiscomment_entry_from_name_value_pair(
                &mut entry,
                k.as_ptr(),
                v.as_ptr(),
            ) == 0
            {
                continue;
            }
            // `copy = false`: girdinin belleği nesneye geçer. Yalnızca bellek bitince
            // başarısız olur; o durumda küçük girdi sızar.
            ffi::FLAC__metadata_object_vorbiscomment_append_comment(obj, entry, 0);
        }
    }
    Ok(obj)
}

fn picture(cover: &super::tags::Cover) -> Result<*mut ffi::FLAC__StreamMetadata, ConvertError> {
    let mime = CString::new(cover.mime.as_str()).map_err(|_| ConvertError::Encode)?;
    unsafe {
        let obj = ffi::FLAC__metadata_object_new(ffi::FLAC__METADATA_TYPE_PICTURE);
        if obj.is_null() {
            return Err(ConvertError::Encode);
        }
        (*obj).data.picture.type_ = ffi::FLAC__STREAM_METADATA_PICTURE_TYPE_FRONT_COVER;
        // `copy = true`: libFLAC kendi kopyasını alır, verilen göstericiye yazmaz.
        let ok = ffi::FLAC__metadata_object_picture_set_mime_type(obj, mime.as_ptr().cast_mut(), 1)
            != 0
            && ffi::FLAC__metadata_object_picture_set_data(
                obj,
                cover.data.as_ptr().cast_mut(),
                cover.data.len() as u32,
                1,
            ) != 0;
        if !ok {
            ffi::FLAC__metadata_object_delete(obj);
            return Err(ConvertError::Encode);
        }
        Ok(obj)
    }
}

unsafe extern "C" fn write_cb<W: Write + Seek>(
    _enc: *const ffi::FLAC__StreamEncoder,
    buffer: *const ffi::FLAC__byte,
    bytes: usize,
    _samples: u32,
    _frame: u32,
    data: *mut c_void,
) -> ffi::FLAC__StreamEncoderWriteStatus {
    let sink = &mut *data.cast::<Sink<W>>();
    let buf = std::slice::from_raw_parts(buffer, bytes);
    match sink.out.write_all(buf) {
        Ok(()) => ffi::FLAC__STREAM_ENCODER_WRITE_STATUS_OK,
        Err(e) => {
            sink.err = Some(e);
            ffi::FLAC__STREAM_ENCODER_WRITE_STATUS_FATAL_ERROR
        }
    }
}

unsafe extern "C" fn seek_cb<W: Write + Seek>(
    _enc: *const ffi::FLAC__StreamEncoder,
    offset: ffi::FLAC__uint64,
    data: *mut c_void,
) -> ffi::FLAC__StreamEncoderSeekStatus {
    let sink = &mut *data.cast::<Sink<W>>();
    match sink.out.seek(SeekFrom::Start(offset)) {
        Ok(_) => ffi::FLAC__STREAM_ENCODER_SEEK_STATUS_OK,
        Err(e) => {
            sink.err = Some(e);
            ffi::FLAC__STREAM_ENCODER_SEEK_STATUS_ERROR
        }
    }
}

unsafe extern "C" fn tell_cb<W: Write + Seek>(
    _enc: *const ffi::FLAC__StreamEncoder,
    offset: *mut ffi::FLAC__uint64,
    data: *mut c_void,
) -> ffi::FLAC__StreamEncoderTellStatus {
    let sink = &mut *data.cast::<Sink<W>>();
    match sink.out.stream_position() {
        Ok(p) => {
            *offset = p;
            ffi::FLAC__STREAM_ENCODER_TELL_STATUS_OK
        }
        Err(e) => {
            sink.err = Some(e);
            ffi::FLAC__STREAM_ENCODER_TELL_STATUS_ERROR
        }
    }
}
