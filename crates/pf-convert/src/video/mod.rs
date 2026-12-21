//! Video ve ffmpeg'li ses dönüşümleri (MP4, MOV, MKV, WEBM, AVI, GIF; videodan ses; sesten
//! M4A). İş, programla gelen `pf-ffmpeg` yan ikilisine yaptırılır (`ffmpeg.rs`).
//!
//! Akış: (1) `ffmpeg -i` dökümünden akışlar okunur (`probe.rs`); (2) hedef kap her akışı
//! olduğu gibi taşıyabiliyorsa akış kopyalanır (hızlı, kayıpsız), taşıyamıyorsa yalnızca o
//! akış kodlanır; (3) ffmpeg, hedef klasördeki geçici dosyamıza (`.pathfinder-<pid>-<n>.tmp`)
//! yazar, biçim `-f` ile zorlanır; (4) bitince dosya boş bir ada bağlanır, var olanın
//! üzerine yazılmaz. İptal, hata ya da panikte ffmpeg öldürülür, geçici dosya silinir; işçi
//! süreç öldürülürse ffmpeg ölüm bağıyla ölür, geçici dosyayı ana süreç siler.
//!
//! Kopya denemesi ffmpeg hatasıyla biterse (kapla uyuşmayan zaman damgaları gibi) iş, bütün
//! akışlar kodlanarak bir kez daha denenir.
//!
//! HDR (PQ/HLG, Dolby Vision 8.x/7) video kodlanırken SDR BT.709'a ton eşlenir (`hdr.rs`);
//! doğru çevrilemeyen HDR'de (Dolby Vision profil 5) `Hdr` hatası verilir. Kopyalamada renk
//! bilgisi ve HDR yan verisi olduğu gibi taşınır.

mod ffmpeg;
pub use ffmpeg::thumbnail;
pub(crate) mod gpu;
use gpu::{Gpu, HwVideo};
mod hdr;
mod probe;
mod settings;

use std::ffi::{OsStr, OsString};
use std::path::Path;

use pf_core::Format;

use crate::write::TempFile;
use crate::{Control, ConvertError, Output};
use ffmpeg::{args, Job, Reporter, Stdout};
use probe::{Probe, Stream};
use settings::*;

/// `src` (`from` biçiminde; video ya da ses) dosyasını `to` biçimine çevirir.
#[allow(clippy::too_many_arguments)]
pub(crate) fn convert(
    src: &Path,
    from: Format,
    to: Format,
    ctl: &Control<'_>,
    dir: &Path,
    stem: &OsStr,
    hw: (HwVideo, Option<&Gpu>),
    keep_metadata: bool,
) -> Result<Output, ConvertError> {
    let bin = ffmpeg::locate()?;
    let rep = Reporter::new(ctl, 0.05);
    let video_src = from.kind() == pf_core::Kind::Video;
    let input = Input {
        demuxer: demuxer(from).ok_or(ConvertError::Unsupported)?,
        file: ffmpeg::file_arg(src)?,
        keep_metadata,
    };
    let probe =
        probe::parse(&ffmpeg::probe(&bin, &input.args(None), ctl)?).ok_or(ConvertError::Decode)?;
    ctl.check()?;

    let path = match to {
        Format::Gif => gif(&bin, &input, &probe, &rep, dir, stem)?,
        Format::Mp3 | Format::Wav | Format::Flac | Format::Ogg if video_src => {
            return audio_via_flac(&bin, &input, &probe, to, ctl, &rep, dir, stem);
        }
        Format::M4a => m4a(&bin, &input, &probe, video_src, &rep, dir, stem)?,
        Format::Mp4 | Format::Mov | Format::Mkv | Format::Webm | Format::Avi => {
            match container(&bin, &input, &probe, to, true, &rep, dir, stem, hw) {
                Err(ConvertError::Decode) if copies_any(&probe, to) => {
                    container(&bin, &input, &probe, to, false, &rep, dir, stem, hw)?
                }
                r => r?,
            }
        }
        _ => return Err(ConvertError::Unsupported),
    };
    rep.report(1.0);
    Ok(Output {
        files: vec![path],
        dir: None,
    })
}

/// Kaynak dosya: demuxer içerikten tanınan biçime zorlanır (oynatma listesi, birleştirme
/// listesi gibi başka dosya açan demuxer'lar hiç seçilemez; MOV'un harici veri başvuruları
/// ffmpeg'de varsayılan olarak kapalı), iç içe açılabilecek protokoller `file` ile sınırlanır
/// (ağ adresi açılamaz).
struct Input {
    demuxer: &'static str,
    file: OsString,
    /// Kaynağın genel etiketleri (konum, cihaz, çekim tarihi) taşınsın mı
    /// ([`crate::Options::keep_metadata`]).
    keep_metadata: bool,
}

impl Input {
    /// Dosyanın genel etiketleri: varsayılanda atılır (`-1`), istenirse kaynaktan (`0`).
    fn global_metadata(&self) -> Vec<OsString> {
        args([
            "-map_metadata:g",
            if self.keep_metadata { "0" } else { "-1" },
        ])
    }

    /// `limit`: yalnızca ilk bu kadar saniye okunur.
    fn args(&self, limit: Option<u32>) -> Vec<OsString> {
        self.args_with(limit, false)
    }

    /// `copy_video`: video akışı kopyalanacak. AVI'de yalnızca çözme sırası zamanı var; B
    /// kareli MPEG-4'te (Xvid/DivX) sunum zamanı boş gelir ve MKV'ye kopya "zaman damgası yok"
    /// diye reddedilir: kopyada zaman damgası ürettirilir. Kodlamada üretilmez: Xvid'in boş
    /// karelerinde (N-VOP) iki kare aynı zamanı alıyor, görüntü bir kare (40 ms) kayıyordu.
    fn args_with(&self, limit: Option<u32>, copy_video: bool) -> Vec<OsString> {
        let mut a = args(["-protocol_whitelist", "file", "-f", self.demuxer]);
        if copy_video && self.demuxer == "avi" {
            a.extend(args(["-fflags", "+genpts"]));
        }
        if let Some(t) = limit {
            a.extend(args(["-t".to_string(), t.to_string()]));
        }
        a.push("-i".into());
        a.push(self.file.clone());
        a
    }
}

fn demuxer(f: Format) -> Option<&'static str> {
    Some(match f {
        Format::Mp4 | Format::Mov | Format::M4a => "mov",
        Format::Mkv | Format::Webm => "matroska",
        Format::Avi => "avi",
        Format::Mp3 => "mp3",
        Format::Wav => "wav",
        Format::Flac => "flac",
        Format::Ogg => "ogg",
        _ => return None,
    })
}

fn muxer(f: Format) -> &'static str {
    match f {
        Format::Mp4 => "mp4",
        Format::Mov => "mov",
        Format::Mkv => "matroska",
        Format::Webm => "webm",
        Format::Avi => "avi",
        Format::Gif => "gif",
        Format::M4a => "ipod",
        Format::Flac => "flac",
        _ => unreachable!("ffmpeg ile yazılmayan biçim"),
    }
}

/// Hedef kap bu video kodlamasını yeniden kodlamadan taşıyabilir mi.
fn video_copy_ok(to: Format, codec: &str) -> bool {
    match to {
        Format::Mp4 => matches!(codec, "h264" | "hevc"),
        Format::Mov => matches!(codec, "h264" | "hevc" | "prores"),
        Format::Mkv => matches!(
            codec,
            "h264" | "hevc" | "vp8" | "vp9" | "av1" | "mpeg4" | "mpeg2video" | "prores"
        ),
        Format::Webm => matches!(codec, "vp8" | "vp9" | "av1"),
        Format::Avi => codec == "mpeg4",
        _ => false,
    }
}

fn audio_copy_ok(to: Format, codec: &str) -> bool {
    match to {
        Format::Mp4 | Format::M4a => matches!(codec, "aac" | "alac"),
        Format::Mov => matches!(
            codec,
            "aac" | "alac" | "pcm_s16le" | "pcm_s16be" | "pcm_s24le" | "pcm_s24be"
        ),
        Format::Mkv => matches!(
            codec,
            "aac"
                | "mp3"
                | "opus"
                | "vorbis"
                | "flac"
                | "alac"
                | "ac3"
                | "eac3"
                | "dts"
                | "truehd"
                | "pcm_s16le"
                | "pcm_s24le"
                | "pcm_f32le"
        ),
        Format::Webm => matches!(codec, "opus" | "vorbis"),
        Format::Avi => matches!(codec, "mp3" | "ac3"),
        _ => false,
    }
}

fn copies_any(p: &Probe, to: Format) -> bool {
    p.video().is_some_and(|v| video_copy_ok(to, &v.codec))
        || p.audios().any(|a| audio_copy_ok(to, &a.codec))
}

/// `-ad:<o> değer` çiftleri.
fn opts(o: usize, list: &[(&str, &str)]) -> Vec<OsString> {
    list.iter()
        .flat_map(|(k, v)| [OsString::from(format!("-{k}:{o}")), OsString::from(*v)])
        .collect()
}

fn opt(o: usize, k: &str, v: impl AsRef<OsStr>) -> [OsString; 2] {
    [format!("-{k}:{o}").into(), v.as_ref().to_os_string()]
}

/// Çıkış akışı `o` olarak eşlenen kaynak akışı: eşleme ve akışın kendi meta verisi (dil,
/// başlık, zaman kodu). Dosyanın genel meta verisi (konum, cihaz, tarih) video kaynaklarında
/// taşınmaz (`-map_metadata:g -1`); bölümler başlıklarıyla taşınır. (`-map_metadata -1`
/// bölüm başlıklarını da silerdi; MP4/MOV'a başlıksız bölüm, var olmayan bir QuickTime bölüm
/// izine başvuruyla yazılıyordu.)
fn map_stream(o: usize, s: &Stream) -> Vec<OsString> {
    args([
        "-map".to_string(),
        format!("0:{}", s.index),
        format!("-map_metadata:s:{o}"),
        format!("0:s:{}", s.index),
    ])
}

/// ffmpeg 9.1'in MP4/MOV yazıcısı başlıksız bölümde QuickTime bölüm izini yazmıyor ama ona
/// başvuruyu yazıyor (okuyucular "Referenced QT chapter track not found" der). Böyle bir bölüm
/// varsa bu hedeflerde bölümler taşınmaz.
fn drop_untitled_chapters(p: &Probe, to: Format) -> Vec<OsString> {
    if p.untitled_chapters > 0 && matches!(to, Format::Mp4 | Format::Mov | Format::M4a) {
        args(["-map_chapters", "-1"])
    } else {
        Vec::new()
    }
}

/// Kodlayıcının zaman tabanı, süzgeç çıkışınınki (kaynağın zaman tabanı) olur. Varsayılanda
/// ffmpeg onu kaynağın tahmini kare hızından türetir; değişken kare hızlı videoda (telefon
/// videoları: ışığa göre 6–20 fps) tahmin ortalamaya düşer ve o ızgaraya sığmayan kareler
/// atılırdı (WhatsApp videosu: 100 karenin 9'u WebM'de, sentetik örnekte 20'si MP4/MOV'da).
fn keep_frame_times(o: usize) -> [OsString; 2] {
    opt(o, "enc_time_base", "filter")
}

/// Video akışını hedefin kodlayıcısıyla kodlama seçenekleri.
/// `tone_map`: HDR kaynağın SDR'ye eşlenmesi (`hdr::prepare`).
fn encode_video(
    o: usize,
    to: Format,
    v: &Stream,
    tone_map: Option<&hdr::ToneMap>,
    gpu: Option<&Gpu>,
) -> Result<Vec<OsString>, ConvertError> {
    if v.codec == "none" {
        return Err(ConvertError::UnsupportedCodec);
    }
    let mut a = Vec::new();
    // 4:2:0 ve çift kenar: H.264/MPEG-4 bunu ister, her oynatıcı açar. 10 bit SDR 8 bite iner;
    // HDR aynı adımda SDR BT.709'a eşlenir.
    let colors = tone_map.map_or(String::new(), |t| format!(":{}", t.scale_opts(true)));
    let scale = format!("scale=w=trunc(iw/2)*2:h=trunc(ih/2)*2{colors}");
    // Kare zamanları kaynaktaki gibi kalır (AVI dışında; AVI sabit kare hızı ister).
    if to != Format::Avi {
        a.extend(keep_frame_times(o));
    }
    if let Some(card) = gpu {
        a.extend(card.encoder(o, v.width, v.height, v.fps, &scale));
        return Ok(a);
    }
    a.extend(opt(o, "filter", format!("{scale},format=yuv420p")));
    match to {
        Format::Mp4 | Format::Mov | Format::Mkv => {
            a.extend(opt(o, "c", H264_ENCODER));
            a.extend(opt(
                o,
                "b",
                h264_bitrate(v.width, v.height, v.fps).to_string(),
            ));
            a.extend(opt(o, "g", gop(v.fps).to_string()));
            a.extend(opts(o, H264_OPTIONS));
        }
        Format::Webm => {
            a.extend(opt(o, "c", VP9_ENCODER));
            a.extend(opt(o, "g", gop(v.fps).to_string()));
            a.extend(opts(o, VP9_OPTIONS));
        }
        Format::Avi => {
            a.extend(opt(o, "c", MPEG4_ENCODER));
            a.extend(opt(o, "g", gop(v.fps).to_string()));
            a.extend(opts(o, MPEG4_OPTIONS));
        }
        _ => return Err(ConvertError::Unsupported),
    }
    Ok(a)
}

/// Ses akışını hedefin kodlayıcısıyla kodlama seçenekleri.
fn encode_audio(o: usize, to: Format, a: &Stream) -> Vec<OsString> {
    let ch = a.channels.unwrap_or(2);
    let mut v = Vec::new();
    let (enc, bitrate, max_ch) = match to {
        Format::Webm => (
            OPUS_ENCODER,
            if ch == 1 {
                OPUS_BITRATE_MONO
            } else {
                OPUS_BITRATE_STEREO
            },
            2,
        ),
        Format::Avi => (
            AC3_ENCODER,
            if ch > 2 {
                AC3_BITRATE_SURROUND
            } else {
                AC3_BITRATE_STEREO
            },
            6,
        ),
        _ => (
            AAC_ENCODER,
            if ch == 1 {
                AAC_BITRATE_MONO
            } else {
                AAC_BITRATE_STEREO
            },
            2,
        ),
    };
    v.extend(opt(o, "c", enc));
    v.extend(opt(o, "b", bitrate));
    if ch > max_ch {
        v.extend(opt(o, "ac", max_ch.to_string()));
    }
    v.extend(opt(o, "filter", AUDIO_TIMELINE));
    v
}

/// Ses kodlanırken zaman çizelgesine uyulsun: zaman damgasındaki boşluk sessizlikle dolar,
/// üst üste binen örnekler atılır. Telefon kaydedicileri yük altında ses karesi düşürebilir,
/// birleştirilmiş kayıtlarda parçalar üst üste biner; kodlayıcı örnekleri art arda yazdığı için
/// (özellikle zaman damgası tutmayan AVI ve WAV/MP3) ses görüntüden kayardı. Sürekli seste
/// hiçbir şey değiştirmez (0,1 sn'den küçük sapmalar yalnızca birikince düzeltilir).
const AUDIO_TIMELINE: &str = "aresample=async=1";

/// Çıkış seçeneklerinin sonu: ilerleme, biçim, geçici dosya.
fn tail(to: Format, tmp: &TempFile) -> Result<Vec<OsString>, ConvertError> {
    let mut a = Vec::new();
    if matches!(to, Format::Mp4 | Format::Mov | Format::M4a) {
        // Dizin başa: web'de ve ağ sürücüsünde indirilmeden oynar.
        a.extend(args(["-movflags", "+faststart"]));
    }
    a.extend(args(["-progress", "pipe:1", "-f", muxer(to)]));
    a.push(ffmpeg::file_arg(tmp.path())?);
    Ok(a)
}

/// Çıktıda gerçekten bir şey var mı (bozuk kaynakta ffmpeg boş dosyayla başarılı çıkabilir).
fn produced(done: &ffmpeg::Done, tmp: &TempFile) -> Result<(), ConvertError> {
    let len = std::fs::metadata(tmp.path()).map(|m| m.len()).unwrap_or(0);
    if empty_output(len, done.out_time_us, done.frames) {
        return Err(ConvertError::Decode);
    }
    Ok(())
}

/// Hiçbir şey yazılmadı mı: dosya boş, ya da ne kare ne zaman ilerledi. HEVC çözücüsü bozuk
/// (ör. sıfırlanmış) kareleri hata vermeden atlıyor; ffmpeg o zaman `frame=0`,
/// `out_time_us=N/A` ile başarıyla çıkıp yalnızca kap başlığından oluşan bir dosya bırakıyordu
/// (HDR bulanık testinde bulundu). Bilinmeyen süre (`N/A`) de "ilerlemedi" sayılır.
fn empty_output(len: u64, out_time_us: Option<i64>, frames: Option<i64>) -> bool {
    len == 0 || (out_time_us.is_none_or(|t| t <= 0) && frames.unwrap_or(0) == 0)
}

/// Çözücü iş parçacığı sınırının uygulandığı en küçük piksel sayısı (1440p'nin üstü).
const LIMIT_DECODE_PIXELS: u64 = 2560 * 1440;

/// Kodlanacak video kaynağının giriş seçenekleri. HDR'de ton eşlemeninkiler (tepe + çözücü
/// sınırı). SDR'de 1440p'nin üstünde çözücü `hdr::DECODE_THREADS` iş parçacığıyla sınırlanır:
/// ffmpeg'in çözücüsü iş parçacığı başına kare tamponu tutar ve 10 bit 4K SDR → WEBM'de tepe
/// bellek 1,64 GB'a çıkıyordu (tavan 1,5 GB). Kodlayıcı darboğaz olduğundan süre değişmez.
fn decode_opts(v: &Stream, tone_map: Option<&hdr::ToneMap>) -> Vec<OsString> {
    if let Some(t) = tone_map {
        return t.input_opts(v.index);
    }
    let pixels = u64::from(v.width.unwrap_or(0)) * u64::from(v.height.unwrap_or(0));
    if pixels > LIMIT_DECODE_PIXELS {
        args(["-threads", hdr::DECODE_THREADS])
    } else {
        Vec::new()
    }
}

#[allow(clippy::too_many_arguments)]
fn container(
    bin: &Path,
    input: &Input,
    p: &Probe,
    to: Format,
    allow_copy: bool,
    rep: &Reporter<'_>,
    dir: &Path,
    stem: &OsStr,
    hw: (HwVideo, Option<&Gpu>),
) -> Result<std::path::PathBuf, ConvertError> {
    let copy_video = allow_copy && p.video().is_some_and(|v| video_copy_ok(to, &v.codec));
    let tone_map = match p.video() {
        Some(v) if !copy_video && v.codec != "none" => {
            hdr::prepare(bin, &input.args(None), v, p.duration, rep, dir)?
        }
        _ => None,
    };
    // HDR tepe ölçümü ortak. Her deneme kendi geçici dosyasını açar; CPU
    // yeniden başlamadan önce hem GPU kilidi hem ilk geçici dosya bırakılır.
    let attempt = |gpu: Option<&Gpu>, tmp: TempFile| -> Result<TempFile, ConvertError> {
        rep.control().check()?;
        let mut a = match gpu {
            Some(card) => card.init().ok_or(ConvertError::Encode)?,
            None => Vec::new(),
        };
        if let Some(v) = p.video().filter(|v| !copy_video && v.codec != "none") {
            a.extend(decode_opts(v, tone_map.as_ref()));
        }
        a.extend(input.args_with(None, copy_video));
        a.extend(input.global_metadata());
        a.extend(drop_untitled_chapters(p, to));
        let mut o = 0;
        if let Some(v) = p.video() {
            a.extend(map_stream(o, v));
            if copy_video {
                a.extend(opt(o, "c", "copy"));
                if v.codec == "hevc" && matches!(to, Format::Mp4 | Format::Mov) {
                    // Apple oynatıcıları HEVC'yi yalnızca `hvc1` etiketiyle açar.
                    a.extend(opt(o, "tag", "hvc1"));
                }
            } else {
                a.extend(encode_video(o, to, v, tone_map.as_ref(), gpu)?);
            }
            o += 1;
        }
        for s in p.audios() {
            if s.codec == "none" {
                // ffmpeg'in tanımadığı ses: atlanır.
                continue;
            }
            a.extend(map_stream(o, s));
            if allow_copy && audio_copy_ok(to, &s.codec) {
                a.extend(opt(o, "c", "copy"));
            } else {
                a.extend(encode_audio(o, to, s));
            }
            o += 1;
        }
        if o == 0 {
            return Err(ConvertError::Decode);
        }
        a.extend(tail(to, &tmp)?);
        let done = ffmpeg::run(
            bin,
            Job {
                args: a,
                stdout: Stdout::Progress,
                stdin: None,
                range: (0.05, 0.95),
                duration: p.duration,
            },
            rep,
        )?;
        produced(&done, &tmp)?;
        Ok(tmp)
    };
    // Çıktı klasörünün yazılabilirliğini GPU kilidi ve gpu_started bildiriminden önce doğrula:
    // yazma izni yoksa ya da disk doluysa GPU denemesi ve CPU yeniden denemesi açılmaz.
    let tmp = TempFile::create(dir)?;
    let finished = if let Some((card, _lock)) = p
        .video()
        .filter(|v| !copy_video && v.codec != "none")
        .and_then(|v| gpu::acquire(hw, to, v))
    {
        (rep.control().gpu_started)();
        match attempt(Some(card), tmp) {
            Ok(t) => t,
            Err(
                ConvertError::Decode
                | ConvertError::Encode
                | ConvertError::ReadOnly
                | ConvertError::MissingComponent
                | ConvertError::UnsupportedCodec,
            ) => {
                rep.control().check()?;
                rep.restart();
                attempt(None, TempFile::create(dir)?)?
            }
            Err(e) => return Err(e),
        }
    } else {
        attempt(None, tmp)?
    };
    finished.commit(dir, stem, to)
}

fn m4a(
    bin: &Path,
    input: &Input,
    p: &Probe,
    video_src: bool,
    rep: &Reporter<'_>,
    dir: &Path,
    stem: &OsStr,
) -> Result<std::path::PathBuf, ConvertError> {
    let s = p.audio().ok_or(ConvertError::NoAudio)?;
    if s.codec == "none" {
        return Err(ConvertError::UnsupportedCodec);
    }
    let mut a = input.args(None);
    if video_src {
        a.extend(input.global_metadata());
        a.extend(drop_untitled_chapters(p, Format::M4a));
        a.extend(map_stream(0, s));
    } else {
        // Ses dosyasının etiketleri (başlık, sanatçı, albüm …) taşınır; kapak resmi taşınmaz.
        a.extend(args(["-map".to_string(), format!("0:{}", s.index)]));
    }
    if audio_copy_ok(Format::M4a, &s.codec) {
        a.extend(opt(0, "c", "copy"));
    } else {
        a.extend(encode_audio(0, Format::M4a, s));
    }
    let tmp = TempFile::create(dir)?;
    a.extend(tail(Format::M4a, &tmp)?);
    let done = ffmpeg::run(
        bin,
        Job {
            args: a,
            stdout: Stdout::Progress,
            stdin: None,
            range: (0.05, 0.95),
            duration: p.duration,
        },
        rep,
    )?;
    produced(&done, &tmp)?;
    tmp.commit(dir, stem, Format::M4a)
}

/// Videodan MP3/WAV/FLAC/OGG: ffmpeg sesi çözüp hızlı bir ara FLAC'a yazar, gerisini ses
/// motorumuz yapar. Böylece ses kaynaklarıyla aynı kodlayıcılar ve ayarlar kullanılır (LAME
/// V2 + ID3, libFLAC, aoTuV), paketlenen ffmpeg'de MP3/Vorbis kodlayıcısı gerekmez; ffmpeg'in
/// çözdüğü çok kanallı AAC/AC-3/Opus da dönüştürülebilir.
#[allow(clippy::too_many_arguments)]
fn audio_via_flac(
    bin: &Path,
    input: &Input,
    p: &Probe,
    to: Format,
    ctl: &Control<'_>,
    rep: &Reporter<'_>,
    dir: &Path,
    stem: &OsStr,
) -> Result<Output, ConvertError> {
    let s = p.audio().ok_or(ConvertError::NoAudio)?;
    if s.codec == "none" {
        return Err(ConvertError::UnsupportedCodec);
    }
    // Kayıpsız kaynaktan 24 bit, kayıplıdan 16 bit (ses motorunun kuralı).
    let lossless = s.codec.starts_with("pcm_")
        || matches!(
            s.codec.as_str(),
            "flac" | "alac" | "truehd" | "mlp" | "wavpack"
        );
    let deep = s
        .sample_fmt
        .as_deref()
        .is_some_and(|f| !f.starts_with("s16") && !f.starts_with("u8"));
    let sample_fmt = if lossless && deep { "s32" } else { "s16" };

    let mut a = input.args(None);
    // Ara FLAC: akış etiketleri hiç, genel etiketler yalnızca istenirse taşınır.
    if input.keep_metadata {
        a.extend(input.global_metadata());
    } else {
        a.extend(args(["-map_metadata", "-1"]));
    }
    a.extend(args(["-map".to_string(), format!("0:{}", s.index)]));
    a.extend(opt(0, "c", "flac"));
    a.extend(opt(0, "compression_level", "0"));
    a.extend(opt(0, "sample_fmt", sample_fmt));
    a.extend(opt(0, "filter", AUDIO_TIMELINE));
    let flac = TempFile::create(dir)?;
    a.extend(tail(Format::Flac, &flac)?);
    let done = ffmpeg::run(
        bin,
        Job {
            args: a,
            stdout: Stdout::Progress,
            stdin: None,
            range: (0.05, 0.5),
            duration: p.duration,
        },
        rep,
    )?;
    produced(&done, &flac)?;
    ctl.check()?;

    let progress = |x: f32| rep.report(0.5 + 0.5 * x);
    let inner = Control {
        cancel: ctl.cancel,
        progress: &progress,
        gpu_started: ctl.gpu_started,
        dir_created: ctl.dir_created,
    };
    let out = crate::audio::convert(flac.path(), to, &inner, dir, stem)?;
    drop(flac);
    rep.report(1.0);
    Ok(out)
}

/// Palet için örneklenen kare hızı: en az ~60 kare (kısa videoda her kare), uzunda saniyede 2.
///
/// Gerçek telefon videosunda her kareden palet çıkarmak 30 sn'lik kaynakta 10–20 sn
/// sürüyordu. Ölçüm (2026-12-20, 3 gerçek klip, GIF'in kaynağa SSIM'i): saniyede 2 kareden
/// çıkarılan palet SSIM'de ±0,001, boyutta ±%0,6 fark etti; palet geçişi 2–6 kat kısaldı
/// (GoPro 23 sn: 18,5 → 3,0 sn). Örnekler ara dosyaya BGRA olarak yazıldığından palet, aynı
/// kareleri doğrudan `palettegen`'e vermekle bit bit aynı çıkıyor.
fn palette_fps(duration: f64) -> f64 {
    let d = if duration.is_finite() && duration > 0.0 {
        duration
    } else {
        f64::from(GIF_MAX_SECONDS)
    };
    (60.0 / d).clamp(2.0, GIF_MAX_FPS)
}

/// GIF: önce ilk 30 sn'den örneklenen karelerden 256 renklik palet çıkarılır (iki ffmpeg
/// çağrısı: örnekler ara dosyaya, sonra palet standart çıktıya PNG), sonra o paletle kodlanır.
/// Tek geçişte (`split`) bütün kareler bellekte beklerdi. İlerleme: örnekleme 0,05 → 0,25,
/// palet 0,3, kodlama 0,3 → 0,95.
fn gif(
    bin: &Path,
    input: &Input,
    p: &Probe,
    rep: &Reporter<'_>,
    dir: &Path,
    stem: &OsStr,
) -> Result<std::path::PathBuf, ConvertError> {
    let v = p.video().ok_or(ConvertError::NoVideo)?;
    if v.codec == "none" {
        return Err(ConvertError::UnsupportedCodec);
    }
    let limit = Some(GIF_MAX_SECONDS);
    let seconds = p.duration.map_or(f64::from(GIF_MAX_SECONDS), |d| {
        d.min(f64::from(GIF_MAX_SECONDS))
    });
    let duration = Some(seconds);
    // HDR: tepe ölçümü yalnızca GIF'e girecek ilk 30 sn'den.
    let tone_map = hdr::prepare(bin, &input.args(limit), v, duration, rep, dir)?;
    // Kaynağın giriş seçenekleri: ölçülen tepe (HDR), çözücü sınırı (büyük kaynak) + kaynak.
    let source = |limit| {
        let mut a = decode_opts(v, tone_map.as_ref());
        a.extend(input.args(limit));
        a
    };
    let mut chain = String::new();
    if v.fps.is_none_or(|f| f > GIF_MAX_FPS + 0.01) {
        chain.push_str(&format!("fps={GIF_MAX_FPS},"));
    }
    // Kare olmayan pikseller düzeltilir, sonra uzun kenar sınıra indirilir (büyütülmez). HDR
    // küçültmeyle aynı adımda (küçük karede, ucuz) SDR'ye eşlenir; çıktı paletin RGB'si.
    chain.push_str(&format!(
        "scale=iw*sar:ih,setsar=1,scale=w='min({m},iw)':h='min({m},ih)':force_original_aspect_ratio=decrease:flags=lanczos",
        m = GIF_MAX_SIDE
    ));
    if let Some(t) = &tone_map {
        chain.push(':');
        chain.push_str(&t.scale_opts(false));
    }

    // 1a: örnek kareler (palet süzgecinin göreceği RGB biçiminde, kayıpsız) geçici dosyaya.
    // Bu geçiş kare kare yazdığı için ilerleme bildirir; `palettegen` ise paleti en sonda
    // verdiğinden onu içeren bir ffmpeg çağrısı bitene dek hiç ilerleme basmaz.
    let samples = TempFile::create(dir)?;
    let mut a = source(limit);
    a.extend(args(["-map".to_string(), format!("0:{}", v.index)]));
    a.extend(opt(
        0,
        "filter",
        format!("{chain},fps={},format=bgra", palette_fps(seconds)),
    ));
    a.extend(args([
        "-c:0",
        "ffvhuff",
        "-progress",
        "pipe:1",
        "-f",
        "nut",
    ]));
    a.push(ffmpeg::file_arg(samples.path())?);
    let done = ffmpeg::run(
        bin,
        Job {
            args: a,
            stdout: Stdout::Progress,
            stdin: None,
            range: (0.05, 0.25),
            duration,
        },
        rep,
    )?;
    produced(&done, &samples)?;

    // 1b: örneklerden 256 renklik palet (en çok 60 kare: kısa sürer), standart çıktıya PNG.
    let mut a = args(["-protocol_whitelist", "file", "-f", "nut", "-i"]);
    a.push(ffmpeg::file_arg(samples.path())?);
    a.extend(opt(0, "filter", GIF_PALETTEGEN));
    a.extend(args([
        "-frames:0",
        "1",
        "-c:0",
        "png",
        "-f",
        "image2pipe",
        "pipe:1",
    ]));
    let pal = ffmpeg::run(
        bin,
        Job {
            args: a,
            stdout: Stdout::Capture,
            stdin: None,
            range: (0.25, 0.25),
            duration: None,
        },
        rep,
    )?;
    drop(samples);
    if pal.stdout.is_empty() {
        return Err(ConvertError::Decode);
    }
    rep.report(0.3);

    let mut a = source(limit);
    a.extend(args([
        "-protocol_whitelist",
        "pipe",
        "-f",
        "png_pipe",
        "-i",
        "pipe:0",
    ]));
    a.extend(args([
        "-filter_complex".to_string(),
        format!("[0:{}]{chain}[x];[x][1:v]{GIF_PALETTEUSE}[o]", v.index),
        "-map".to_string(),
        "[o]".to_string(),
    ]));
    a.extend(keep_frame_times(0));
    let tmp = TempFile::create(dir)?;
    a.extend(tail(Format::Gif, &tmp)?);
    let done = ffmpeg::run(
        bin,
        Job {
            args: a,
            stdout: Stdout::Progress,
            stdin: Some(&pal.stdout),
            range: (0.3, 0.95),
            duration,
        },
        rep,
    )?;
    produced(&done, &tmp)?;
    tmp.commit(dir, stem, Format::Gif)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_encoded_is_an_empty_output() {
        // Başlıktan ibaret dosya: kare yok, süre bilinmiyor ya da sıfır.
        assert!(empty_output(514, None, Some(0)));
        assert!(empty_output(514, Some(0), Some(0)));
        assert!(empty_output(514, None, None));
        assert!(empty_output(0, Some(1_000_000), Some(25)));
        // Kareli video; yalnızca ses (kare sayısı 0 ama süre ilerlemiş).
        assert!(!empty_output(9000, Some(1_000_000), Some(25)));
        assert!(!empty_output(9000, Some(1_000_000), Some(0)));
        assert!(!empty_output(9000, None, Some(3)));
    }

    #[test]
    fn copy_rules() {
        assert!(video_copy_ok(Format::Mp4, "h264"));
        assert!(video_copy_ok(Format::Mp4, "hevc"));
        assert!(!video_copy_ok(Format::Mp4, "vp9"));
        assert!(video_copy_ok(Format::Webm, "vp9"));
        assert!(!video_copy_ok(Format::Webm, "h264"));
        assert!(video_copy_ok(Format::Mkv, "vp9"));
        assert!(!video_copy_ok(Format::Avi, "h264"));
        assert!(audio_copy_ok(Format::Mp4, "aac"));
        assert!(!audio_copy_ok(Format::Mp4, "opus"));
        assert!(audio_copy_ok(Format::Mov, "pcm_s16le"));
        assert!(audio_copy_ok(Format::Webm, "opus"));
        assert!(audio_copy_ok(Format::Avi, "mp3"));
        assert!(!audio_copy_ok(Format::Avi, "aac"));
    }

    #[test]
    fn palette_is_built_from_at_least_sixty_frames() {
        assert_eq!(palette_fps(30.0), 2.0);
        assert_eq!(palette_fps(10.0), 6.0);
        assert_eq!(palette_fps(2.0), GIF_MAX_FPS);
        assert_eq!(palette_fps(0.0), 2.0);
        assert_eq!(palette_fps(f64::NAN), 2.0);
    }

    #[test]
    fn per_stream_options() {
        let v: Vec<String> = opts(1, &[("crf", "32"), ("b", "0")])
            .into_iter()
            .map(|s| s.into_string().unwrap())
            .collect();
        assert_eq!(v, ["-crf:1", "32", "-b:1", "0"]);
    }

    #[test]
    fn large_sources_are_decoded_with_few_threads() {
        let v = |w: u32, h: u32| Stream {
            index: 0,
            kind: probe::Kind::Video,
            codec: "hevc".into(),
            attached_pic: false,
            default: true,
            width: Some(w),
            height: Some(h),
            fps: Some(50.0),
            channels: None,
            sample_fmt: None,
            color: Default::default(),
            dovi: None,
        };
        let s = |a: Vec<OsString>| -> Vec<String> {
            a.into_iter().map(|x| x.into_string().unwrap()).collect()
        };
        // 10 bit 4K SDR → WEBM: çözücünün kare tamponları yüzünden tepe 1,64 GB'tı (tavan 1,5).
        assert_eq!(s(decode_opts(&v(3840, 2160), None)), ["-threads", "4"]);
        assert_eq!(s(decode_opts(&v(2160, 3840), None)), ["-threads", "4"]);
        // 1440p ve altı: sınır yok (bellek düşük, hız korunur).
        assert!(decode_opts(&v(2560, 1440), None).is_empty());
        assert!(decode_opts(&v(1920, 1080), None).is_empty());
    }

    #[test]
    fn surround_audio_is_downmixed_for_aac_and_opus() {
        let s = Stream {
            index: 1,
            kind: probe::Kind::Audio,
            codec: "ac3".into(),
            attached_pic: false,
            default: true,
            width: None,
            height: None,
            fps: None,
            channels: Some(6),
            sample_fmt: None,
            color: Default::default(),
            dovi: None,
        };
        let has_ac = |v: Vec<OsString>| v.iter().any(|x| x == "-ac:0");
        assert!(has_ac(encode_audio(0, Format::Mp4, &s)));
        assert!(has_ac(encode_audio(0, Format::Webm, &s)));
        assert!(!has_ac(encode_audio(0, Format::Avi, &s)));
    }
}
