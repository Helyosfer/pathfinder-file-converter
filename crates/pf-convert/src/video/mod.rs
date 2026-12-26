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
//! Altyazı hedef kabın taşıyabildiği türde yazılır ([`subtitle_codec`]); taşınamayan altyazı, kullanılmayan
//! ses parçası, kapak resmi ve GIF'e sığmayan bölüm sonucun notlarında söylenir.
//!
//! HDR (PQ/HLG, Dolby Vision 8.x/7) video kodlanırken SDR BT.709'a ton eşlenir (`hdr.rs`);
//! doğru çevrilemeyen HDR'de (Dolby Vision profil 5) `Hdr` hatası verilir. Kopyalamada renk
//! bilgisi ve HDR yan verisi olduğu gibi taşınır.
//!
//! H.264'ün CPU kodlaması (MP4/MOV/MKV'ye yeniden kodlama) isteğe bağlı OpenH264 bileşeniyle
//! yapılır (`crate::openh264`). Bileşen yoksa ffmpeg kodlamaya hiç başlatılmadan `NeedsH264`
//! döner; geçici dosya kalmaz. GPU kodlaması bileşene bağlı değildir; GPU başarısız olursa
//! bileşen varsa CPU'da bir kez daha denenir, yoksa `NeedsH264` (döngü yok). Diğer rotalar
//! (akış kopyası, WEBM, GIF, AVI, ses) bileşenden etkilenmez.
//!
//! GPU'da aynı anda tek kodlama yapılır (`gpu::GpuSlot`). Yuva doluyken bileşen varsa iş CPU'da
//! yapılır; bileşen yoksa iş sırasını bekler ([`WhenBusy`]). Dolu yuva hiçbir zaman `NeedsH264`
//! sayılmaz.

mod ffmpeg;
pub use ffmpeg::thumbnail;
pub(crate) mod gif_shrink;
pub(crate) mod gpu;
use gpu::{Gpu, GpuSlot, HwVideo, SlotError, WhenBusy};
mod hdr;
mod probe;
mod settings;

use std::ffi::{OsStr, OsString};
use std::path::Path;

use pf_core::{Format, Recording};

use crate::openh264::H264Codec;
use crate::write::TempFile;
use crate::{Control, ConvertError, Output};
pub(crate) use ffmpeg::{args, locate, run, Job, Reporter, Stdout};
use probe::{Probe, Stream};
use settings::*;

/// Ekran kartı tercihi: ayar, sınanmış kart ve yuva doluyken ne yapılacağı.
#[derive(Clone, Copy)]
pub(crate) struct Hw<'a> {
    pub mode: HwVideo,
    pub gpu: Option<&'a Gpu>,
    pub when_busy: WhenBusy,
}

/// `src` (`from` biçiminde; video ya da ses) dosyasını `to` biçimine çevirir.
#[allow(clippy::too_many_arguments)]
pub(crate) fn convert(
    src: &Path,
    from: Format,
    to: Format,
    ctl: &Control<'_>,
    dir: &Path,
    stem: &OsStr,
    hw: Hw<'_>,
    keep_metadata: bool,
    h264: Option<&H264Codec>,
) -> Result<Output, ConvertError> {
    let bin = ffmpeg::locate()?;
    let rep = Reporter::new(ctl, 0.05);
    let video_src = from.kind() == pf_core::Kind::Video;
    let mut input = Input {
        demuxer: demuxer(from).ok_or(ConvertError::Unsupported)?,
        file: ffmpeg::file_arg(src)?,
        len: std::fs::metadata(src).map_or(0, |m| m.len()),
        skip: 0,
        mend: true,
        keep_metadata,
    };
    let probe = look(&bin, &mut input, from, src, ctl)?;
    ctl.check()?;

    let mut notes = missing(&probe, to, keep_metadata);
    let path = match to {
        Format::Gif => gif(&bin, &input, &probe, &rep, dir, stem)?,
        Format::Mp3 | Format::Wav | Format::Flac | Format::Ogg if video_src => {
            let out = audio_via_flac(&bin, &input, &probe, to, ctl, &rep, dir, stem)?;
            let more = out.notes.iter().filter(|n| !notes.contains(n));
            let notes = notes.iter().chain(more).copied().collect();
            return Ok(Output { notes, ..out });
        }
        Format::M4a => {
            if probe.audio().is_some_and(|a| merges_channels(to, a, true)) {
                notes.push("surround");
            }
            m4a(&bin, &input, &probe, video_src, &rep, dir, stem)?
        }
        Format::Mp4 | Format::Mov | Format::Mkv | Format::Webm | Format::Avi => {
            let enc = Encoders { hw, h264 };
            let texts = probe
                .subtitles()
                .any(|s| subtitle_codec(to, &s.codec).is_some());
            let mut done = Err(ConvertError::Decode);
            let mut ways = vec![(true, true)];
            if copies_picture(&probe, to) && copies_sound(&probe, to) {
                // Tek bir bozuk ses paketi kopyayı durdurur: görüntü yine olduğu gibi geçsin.
                ways.push((true, false));
            }
            if copies_picture(&probe, to) || copies_sound(&probe, to) {
                ways.push((false, false));
            }
            // Bozuk altyazı da videoyu düşürmesin: her yol önce altyazılı, sonra altyazısız denenir.
            for ((picture, sound), subtitles) in
                ways.into_iter().flat_map(|w| [(w, true), (w, false)])
            {
                if !subtitles && !texts {
                    continue;
                }
                let how = How {
                    picture,
                    sound,
                    subtitles,
                };
                done = container(&bin, &input, &probe, to, how, &rep, dir, stem, enc);
                if done != Err(ConvertError::Decode) {
                    break;
                }
            }
            let (path, copied, subtitles) = done?;
            if texts && !subtitles && !notes.contains(&"subtitles") {
                notes.push("subtitles");
            }
            if probe.audios().any(|a| merges_channels(to, a, copied)) {
                notes.push("surround");
            }
            path
        }
        _ => return Err(ConvertError::Unsupported),
    };
    rep.report(1.0);
    Ok(Output {
        files: vec![path],
        dir: None,
        notes,
    })
}

/// Kaynakta olup `to`'ya girmeyenler. Biçimin kendisinden belli olanlar (GIF'te ses, ses dosyasında
/// görüntü) söylenmez.
fn missing(p: &Probe, to: Format, keep_metadata: bool) -> Vec<&'static str> {
    let sound = to.kind() == pf_core::Kind::Audio;
    let audible = to != Format::Gif;
    let too_long = |d: f64| d > f64::from(GIF_MAX_SECONDS) + 0.5;
    let lost_text = |s: &Stream| subtitle_codec(to, &s.codec).is_none();
    [
        ("subtitles", !sound && p.subtitles().any(lost_text)),
        ("otherChannels", p.other_channels),
        ("otherParts", p.other_parts),
        (
            "unreadableSound",
            audible && !sound && p.audio().is_none() && p.unreadable_sounds,
        ),
        (
            "otherAudio",
            sound && p.audios().count() > 1
                || audible && p.audio().is_some() && p.unreadable_sounds,
        ),
        ("songInfo", sound && p.song && !keep_metadata),
        ("coverArt", to != Format::Gif && p.cover()),
        (
            "afterThirtySeconds",
            to == Format::Gif && p.duration.is_some_and(too_long),
        ),
    ]
    .into_iter()
    .filter_map(|(code, lost)| lost.then_some(code))
    .collect()
}

/// Kaynağın akışları. Yayın kaydında (MPEG-TS) dosyanın başı yanıltabilir; her yerinden alınan örneklere de bakılır.
fn look(
    bin: &Path,
    input: &mut Input,
    from: Format,
    src: &Path,
    ctl: &Control<'_>,
) -> Result<Probe, ConvertError> {
    let mut dump = ffmpeg::probe(bin, &input.args(None), ctl)?;
    let mut survey = Recording::default();
    if from == Format::Ts {
        survey = Recording::survey(src);
        // Kaydın çoğunu tutan akış başta hiç görünmüyorsa uzun bir reklamın arkasındadır: oradan okunur.
        if let Some(film) = survey.busiest().filter(|id| !probe::lists(&dump, *id)) {
            input.skip = survey.start(src, film).unwrap_or(0);
            let behind = ffmpeg::probe(bin, &input.args(None), ctl)?;
            if probe::lists(&behind, film) {
                dump = behind;
            } else {
                input.skip = 0;
            }
        }
    }
    // LCEVC katmanlı kayıtta ffmpeg 9.1 girişteki süzgeçten sonra hiç kare vermiyor.
    input.mend = !dump.contains("Video: lcevc");
    let mut p = probe::parse_recording(&dump, &survey).ok_or(ConvertError::Decode)?;
    if from == Format::Ts {
        p.other_parts |= input.skip > 0;
        // Yayın düz görüntüyle başlayıp taramalıya dönebilir; süzgeç yalnız öyle işaretli karelere dokunur.
        p.streams.iter_mut().for_each(|s| s.interlaced = true);
        p.duration = p
            .duration
            .filter(|d| p.video().is_none() || plausible(*d, input.len));
    }
    Ok(p)
}

/// Zamanı baştan başlayan parçalar eklenmiş kayıtta ffmpeg 32 saniyeye 26 saat der: görüntü saniyede en az 8 KB
/// tutmuyorsa süre bilinmiyor sayılır.
fn plausible(seconds: f64, len: u64) -> bool {
    len as f64 / seconds > 8000.0
}

/// Ses dosyasına çevrilecek ses.
fn sound(p: &Probe) -> Result<&Stream, ConvertError> {
    p.audio().ok_or(match p.unreadable_sounds {
        true => ConvertError::UnsupportedCodec,
        false => ConvertError::NoAudio,
    })
}

/// Altyazının `to` kabına nasıl gireceği: olduğu gibi (`copy`) ya da kabın metin türüne çevrilerek.
/// Resim olarak saklanan altyazı (Blu-ray, DVD) yalnız MKV'ye girer; AVI ve GIF altyazı taşımaz.
fn subtitle_codec(to: Format, codec: &str) -> Option<&'static str> {
    let text = matches!(
        codec,
        "subrip" | "ass" | "ssa" | "webvtt" | "mov_text" | "text"
    );
    match (to, codec) {
        (Format::Mp4 | Format::Mov, _) if text => Some("mov_text"),
        (Format::Webm, "webvtt") => Some("copy"),
        (Format::Webm, _) if text => Some("webvtt"),
        (Format::Mkv, "mov_text" | "text") => Some("subrip"),
        (Format::Mkv, "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle") => Some("copy"),
        (Format::Mkv, _) if text => Some("copy"),
        _ => None,
    }
}

/// Kaynak dosya: demuxer içerikten tanınan biçime zorlanır (oynatma listesi, birleştirme
/// listesi gibi başka dosya açan demuxer'lar hiç seçilemez; MOV'un harici veri başvuruları
/// ffmpeg'de varsayılan olarak kapalı), iç içe açılabilecek protokoller `file` ile sınırlanır
/// (ağ adresi açılamaz).
struct Input {
    demuxer: &'static str,
    file: OsString,
    /// Dosyanın boyu (bayt) ve başından atlanan bölümü ([`look`]).
    len: u64,
    skip: u64,
    /// Yayın kaydında karelerin bozuk ya da eksik zamanı onarılsın mı.
    mend: bool,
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
        if self.demuxer == "mpegts" {
            // 4K kayıtta ses ilk megabaytlardan, sessiz açılışta ilk saniyelerden sonra gelir; ffmpeg'in kendi
            // sınırları (5 MB, 7 sn) ona yetmiyor.
            a.extend(args([
                "-probesize",
                "50000000",
                "-analyzeduration",
                "30000000",
            ]));
            // Çekişi zayıf yayında bir karenin gösterme zamanı bozulup saatlerce ileri yazılmış olabilir. Çözme
            // zamanıyla arasında 10 sn'den çok fark olamaz; varsa çözme zamanı kullanılır. Zamanı hiç yazılmamış
            // kareyi çözücü sıraya koyar, kopyada ise bir zaman verilmezse yazıcı reddeder.
            let far = "gt(abs(PTS-DTS),10/TB)";
            let time = if copy_video {
                format!("if(eq(DTS,NOPTS),if(eq(PTS,NOPTS),PREV_OUTPTS+1,PTS),if(eq(PTS,NOPTS)+{far},DTS,PTS))")
            } else {
                format!("if(eq(PTS,NOPTS)+eq(DTS,NOPTS),PTS,if({far},DTS,PTS))")
            };
            if self.mend {
                a.extend(args(["-bsf:v".to_string(), format!("setts=pts='{time}'")]));
            }
            if self.skip > 0 {
                a.extend(args([
                    "-skip_initial_bytes".to_string(),
                    self.skip.to_string(),
                ]));
            }
        }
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
        Format::Ts => "mpegts",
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
                | "mp2"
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

fn copies_picture(p: &Probe, to: Format) -> bool {
    p.video().is_some_and(|v| video_copy_ok(to, &v.codec))
}

fn copies_sound(p: &Probe, to: Format) -> bool {
    p.audios().any(|a| sound_copy_ok(to, a))
}

/// AVI'de zaman yazmaz: sonradan başlayan ses kopyalanırsa öne kayar, başına sessizlik konarak kodlanır.
fn sound_copy_ok(to: Format, a: &Stream) -> bool {
    audio_copy_ok(to, &a.codec) && (to != Format::Avi || a.start < 0.04)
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

/// Çıkış akışı `o` olarak eşlenen kaynak akışı ve akışın meta verisi.
///
/// `keep` (gelişmiş modda metadata koruma): akışın bütün etiketleri kaynaktan taşınır (başlık, handler
/// adı, zaman kodu, dil). Varsayılan: akışın etiketleri atılır (`-map_metadata:s:o -1`), yalnızca oynatıcının
/// ses/altyazı seçimi için gereken dil yeniden yazılır. Yön, renk, HDR ve zaman tabanı etiket değil akış
/// bilgisidir (yan veri, kodlayıcı parametresi); bundan etkilenmez. Kapsayıcının kendi yazdığı alanlar
/// (`encoder`, varsayılan handler adı) kaynaktan gelmez.
///
/// Dosyanın genel meta verisi (konum, cihaz, tarih) ayrıca `Input::global_metadata` ile atılır. Bölümler
/// zamanları ve başlıklarıyla taşınır: başlıklar içeriğin yapısıdır (kullanıcının ya da yazarın koyduğu
/// "Giriş", "Son"). (`-map_metadata -1` bölüm başlıklarını da silerdi; MP4/MOV'a başlıksız bölüm, var
/// olmayan bir QuickTime bölüm izine başvuruyla yazılıyordu.)
fn map_stream(o: usize, s: &Stream, keep: bool) -> Vec<OsString> {
    let mut a = args(["-map".to_string(), format!("0:{}", s.index)]);
    if keep {
        a.extend(args([
            format!("-map_metadata:s:{o}"),
            format!("0:s:{}", s.index),
        ]));
    } else {
        a.extend(args([format!("-map_metadata:s:{o}"), "-1".to_string()]));
        if let Some(lang) = &s.language {
            a.extend(args([
                format!("-metadata:s:{o}"),
                format!("language={lang}"),
            ]));
        }
    }
    a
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

/// Ses ya da altyazıyı olduğu gibi geçirme. Kopya ilk "başlangıç noktası" paketini bekler; kimi yayın kaydında
/// ses paketleri öyle işaretlenmemiştir ve hepsi atlanırdı (`copyinkf`).
fn copy_all(o: usize) -> [OsString; 3] {
    let [c, copy] = opt(o, "c", "copy");
    [c, copy, format!("-copyinkf:{o}").into()]
}

/// Eski kameralar (AVCHD) ve araç kameraları çekim tarihini, konumu ve modeli görüntü akışının içine de yazar. Etiketler
/// atılırken onlar da kopyadan çıkarılır (kendi süzgecimiz, `scripts/ffmpeg/patches/30-*`); karelere dokunulmaz.
fn clean_picture(o: usize, v: &Stream, keep: bool) -> Vec<OsString> {
    if keep || !matches!(v.codec.as_str(), "h264" | "hevc") {
        return Vec::new();
    }
    opt(o, "bsf", "drop_user_data").into()
}

/// Taramalı görüntüde (TV yayını, eski kamera) karenin tek ve çift satırları farklı anlara aittir: kodlamadan önce
/// tek kareye çevrilir. Kopyada dokunulmaz, oynatıcı kendisi çevirir.
fn whole_frames(v: &Stream) -> &'static str {
    if v.interlaced {
        "bwdif=mode=send_frame:deint=interlaced,"
    } else {
        ""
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
    let whole = whole_frames(v);
    let scale = format!("{whole}scale=w=trunc(iw/2)*2:h=trunc(ih/2)*2{colors}");
    // Kare zamanları kaynaktaki gibi kalır (AVI dışında; AVI sabit kare hızı ister).
    if to != Format::Avi {
        a.extend(keep_frame_times(o));
    }
    if let Some(card) = gpu {
        a.extend(card.encoder(o, v.width, v.height, v.fps, &scale));
        return Ok(a);
    }
    let grow = match to {
        Format::Mp4 | Format::Mov | Format::Mkv => h264_grow(v.width, v.height),
        _ => 1,
    };
    let grown = if grow > 1 {
        format!(",scale=w=iw*{grow}:h=ih*{grow}")
    } else {
        String::new()
    };
    a.extend(opt(o, "filter", format!("{scale}{grown},format=yuv420p")));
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

/// Kısa kenarı kodlayıcının alt sınırına ([`H264_MIN_SIDE`]) çıkaran en küçük tam kat.
fn h264_grow(w: Option<u32>, h: Option<u32>) -> u32 {
    let side = w.unwrap_or(H264_MIN_SIDE).min(h.unwrap_or(H264_MIN_SIDE)) & !1;
    H264_MIN_SIDE.div_ceil(side.max(1))
}

/// Hedefin kodlayıcısına verilen en çok kanal.
fn max_channels(to: Format) -> u32 {
    if to == Format::Avi {
        6
    } else {
        2
    }
}

/// Akış yeniden kodlanırken kanalları birleştiriliyor mu (5.1 → stereo).
fn merges_channels(to: Format, a: &Stream, allow_copy: bool) -> bool {
    let copied = allow_copy && sound_copy_ok(to, a);
    !copied && a.channels.is_some_and(|n| n > max_channels(to))
}

/// Ses akışını hedefin kodlayıcısıyla kodlama seçenekleri.
fn encode_audio(o: usize, to: Format, a: &Stream) -> Vec<OsString> {
    let ch = a.channels.unwrap_or(2);
    let mut v = Vec::new();
    let (enc, bitrate) = match to {
        Format::Webm => (
            OPUS_ENCODER,
            if ch == 1 {
                OPUS_BITRATE_MONO
            } else {
                OPUS_BITRATE_STEREO
            },
        ),
        Format::Avi => (
            AC3_ENCODER,
            if ch > 2 {
                AC3_BITRATE_SURROUND
            } else {
                AC3_BITRATE_STEREO
            },
        ),
        _ => (
            AAC_ENCODER,
            if ch == 1 {
                AAC_BITRATE_MONO
            } else {
                AAC_BITRATE_STEREO
            },
        ),
    };
    v.extend(opt(o, "c", enc));
    v.extend(opt(o, "b", bitrate));
    if ch > max_channels(to) {
        v.extend(opt(o, "ac", max_channels(to).to_string()));
    }
    let from_the_start = if to == Format::Avi {
        ":first_pts=0"
    } else {
        ""
    };
    v.extend(opt(
        o,
        "filter",
        format!("{AUDIO_TIMELINE}{from_the_start}"),
    ));
    v
}

/// Ses kodlanırken zaman çizelgesine uyulsun: zaman damgasındaki boşluk sessizlikle dolar,
/// üst üste binen örnekler atılır. Telefon kaydedicileri yük altında ses karesi düşürebilir,
/// birleştirilmiş kayıtlarda parçalar üst üste biner; kodlayıcı örnekleri art arda yazdığı için
/// (özellikle zaman damgası tutmayan AVI ve WAV/MP3) ses görüntüden kayardı. Sürekli seste
/// hiçbir şey değiştirmez (0,1 sn'den küçük sapmalar yalnızca birikince düzeltilir).
const AUDIO_TIMELINE: &str = "aresample=async=1";

/// Kodlanacak görüntünün eni, boyu ve kare hızı.
type Picture = (Option<u32>, Option<u32>, Option<f64>);

/// Çıktının kestirilen boyu: kopyada kaynak kadar, kodlamada hedef bit hızı ve süre kadar (hangisi büyükse). Süresi
/// bilinmeyen kaynağın çıktısı onun katları olabilir.
fn output_size(source: u64, encoded: Option<Picture>, seconds: Option<f64>) -> u64 {
    let bytes = |(w, h, fps)| match seconds {
        Some(s) => (h264_bitrate(w, h, fps) as f64 / 8.0 * s) as u64,
        None => source * 20,
    };
    source.max(encoded.map_or(0, bytes))
}

/// MP4 ve MOV'un dizini ancak sonda belli olur; başa almak için bütün dosya bir kez daha yazılır. Bundan büyük
/// çıktıda sonda kalır: film boyunda hem süreyi hem diske yazılanı ikiye katlar, yavaş diskte iş o sırada
/// sessiz kaldığı için donmuş sayılıp durdurulabilirdi. Oynatıcılar sondaki dizini de okur.
const INDEX_FIRST_UP_TO: u64 = 256 << 20;

/// Çıkış seçeneklerinin sonu: ilerleme, biçim, geçici dosya. `size`: çıktının kestirilen boyu.
fn tail(to: Format, tmp: &TempFile, size: u64) -> Result<Vec<OsString>, ConvertError> {
    let mut a = Vec::new();
    let indexed = matches!(to, Format::Mp4 | Format::Mov | Format::M4a);
    if indexed && size <= INDEX_FIRST_UP_TO {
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

/// Videonun hedef kaba hangi yolla yazılacağı.
#[derive(Clone, Copy)]
struct How {
    /// Kabın taşıyabildiği görüntü ve ses kodlanmadan geçer.
    picture: bool,
    sound: bool,
    subtitles: bool,
}

/// Video kodlayıcıları: GPU (varsa) ve CPU H.264 için isteğe bağlı bileşen.
#[derive(Clone, Copy)]
struct Encoders<'a> {
    hw: Hw<'a>,
    h264: Option<&'a H264Codec>,
}

/// CPU'da bu hedefe video kodlamak isteğe bağlı H.264 bileşenini (libopenh264) ister mi. Windows'ta
/// hiç istemez: işletim sisteminin kodlayıcısı kullanılır (`settings::H264_ENCODER`).
fn cpu_needs_component(to: Format) -> bool {
    !cfg!(windows) && matches!(to, Format::Mp4 | Format::Mov | Format::Mkv)
}

/// Yazılan dosya, sesin kodlanmadan geçmesine izin verilip verilmediği ve taşınabilen altyazıların
/// eksiksiz girip girmediği.
#[allow(clippy::too_many_arguments)]
fn container(
    bin: &Path,
    input: &Input,
    p: &Probe,
    to: Format,
    how: How,
    rep: &Reporter<'_>,
    dir: &Path,
    stem: &OsStr,
    enc: Encoders<'_>,
) -> Result<(std::path::PathBuf, bool, bool), ConvertError> {
    let subtitles = std::cell::Cell::new(how.subtitles);
    let hw = enc.hw;
    let copy_video = how.picture && copies_picture(p, to);
    let encoded = p.video().filter(|v| !copy_video && v.codec != "none");
    let size = output_size(
        input.len,
        encoded.map(|v| (v.width, v.height, v.fps)),
        p.duration,
    );
    // CPU denemesi libopenh264 kullanacaksa bileşen gerekir. GPU denenemeyecekse (hedef, boyut,
    // ayar ya da kart) bileşensiz iş burada, ffmpeg ve geçici dosya açılmadan biter.
    let cpu_h264 = encoded.is_some() && cpu_needs_component(to);
    let cpu_ready = !cpu_h264 || enc.h264.is_some();
    // Otomatik eşik "hafif iş işlemcide daha iyi" demektir. İşlemci bu işi yapamıyorsa eşiğin
    // anlamı kalmaz: çalışan kart varken kullanıcıdan bileşen istenmez.
    let mut hw = hw;
    if !cpu_ready && hw.mode == HwVideo::Auto {
        hw.mode = HwVideo::On;
    }
    if !cpu_ready {
        // Sırayı ana süreç yönetiyorsa GPU'ya uygun iş burada, uzun HDR ölçümünden önce geri
        // döner; yuva doluluğu bileşen eksikliği sayılmaz.
        if hw.when_busy == WhenBusy::Defer && encoded.is_some_and(|v| gpu::wanted(hw.mode, to, v)) {
            return Err(ConvertError::GpuBusy);
        }
        if !encoded.is_some_and(|v| gpu::may_try(hw, to, v)) {
            return Err(ConvertError::NeedsH264);
        }
        if hw.when_busy == WhenBusy::Report {
            drop(GpuSlot::try_take()?);
        }
    }
    let cpu_codec = || -> Result<Option<&H264Codec>, ConvertError> {
        match (cpu_h264, enc.h264) {
            (false, _) => Ok(None),
            (true, Some(c)) => Ok(Some(c)),
            (true, None) => Err(ConvertError::NeedsH264),
        }
    };
    let tone_map = match p.video() {
        Some(v) if !copy_video && v.codec != "none" => {
            hdr::prepare(bin, &input.args(None), v, p.duration, rep, dir)?
        }
        _ => None,
    };
    // HDR tepe ölçümü ortak. Her deneme kendi geçici dosyasını açar; CPU
    // yeniden başlamadan önce hem GPU kilidi hem ilk geçici dosya bırakılır.
    let attempt =
        |gpu: Option<&Gpu>, tmp: TempFile, rep: &Reporter<'_>| -> Result<TempFile, ConvertError> {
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
                a.extend(map_stream(o, v, input.keep_metadata));
                if copy_video {
                    a.extend(opt(o, "c", "copy"));
                    a.extend(clean_picture(o, v, input.keep_metadata));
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
                a.extend(map_stream(o, s, input.keep_metadata));
                if how.sound && sound_copy_ok(to, s) {
                    a.extend(copy_all(o));
                } else {
                    a.extend(encode_audio(o, to, s));
                }
                o += 1;
            }
            if o == 0 {
                return Err(ConvertError::Decode);
            }
            for s in p.subtitles().filter(|_| how.subtitles) {
                if let Some(codec) = subtitle_codec(to, &s.codec) {
                    a.extend(map_stream(o, s, input.keep_metadata));
                    match codec {
                        "copy" => a.extend(copy_all(o)),
                        _ => a.extend(opt(o, "c", codec)),
                    }
                    o += 1;
                }
            }
            a.extend(tail(to, &tmp, size)?);
            // Bileşenin tanıtıcısı yalnızca libopenh264'lü CPU denemesine geçer, GPU'ya geçmez.
            let h264 = match gpu {
                Some(_) => None,
                None => cpu_codec()?,
            };
            let done = ffmpeg::run(
                bin,
                Job {
                    args: a,
                    stdout: Stdout::Progress,
                    stdin: None,
                    range: (0.05, 0.95),
                    duration: p.duration,
                    h264,
                },
                rep,
            )?;
            produced(&done, &tmp)?;
            // Kopya ilk anahtar kareyi bekler: öyle bir karesi olmayan kayıtta yalnız ses yazılır.
            if p.video().is_some() && done.frames == Some(0) {
                return Err(ConvertError::Decode);
            }
            subtitles.set(how.subtitles && !done.subtitles_lost);
            Ok(tmp)
        };
    // Çıktı klasörünün yazılabilirliğini GPU kilidi ve gpu_started bildiriminden önce doğrula:
    // yazma izni yoksa ya da disk doluysa GPU denemesi ve CPU yeniden denemesi açılmaz.
    let mut tmp = TempFile::create(dir)?;
    let mut held = None;
    if let Some(card) = hw
        .gpu
        .filter(|_| encoded.is_some_and(|v| gpu::may_try(hw, to, v)))
    {
        held = match GpuSlot::try_take() {
            Ok(slot) => Some((card, slot)),
            // CPU kodlayabiliyor: yuva dolu ya da kullanılamıyor diye beklenmez, iş CPU'da yapılır.
            Err(_) if cpu_ready => None,
            Err(SlotError::Busy) if hw.when_busy == WhenBusy::Wait => {
                // Beklerken kullanıcının klasöründe boş geçici dosya durmasın.
                drop(tmp);
                let ctl = rep.control();
                let slot = GpuSlot::wait(ctl.cancel, ctl.gpu_waiting)?;
                tmp = TempFile::create(dir)?;
                Some((card, slot))
            }
            Err(e) => return Err(e.into()),
        };
    }
    let finished = if let Some((card, slot)) = held {
        (rep.control().gpu_started)();
        // İlerledikçe kilit dosyası tazelenir: bekleyenler yaşayan işi donmuş sahipten ayırır.
        let progress = |p: f32| {
            slot.beat();
            rep.report(p);
        };
        let ctl = Control {
            progress: &progress,
            ..*rep.control()
        };
        let rep_gpu = Reporter::new(&ctl, 0.).on_card(gpu::first_frame_limit());
        let tried = attempt(Some(card), tmp, &rep_gpu);
        drop(slot);
        match tried {
            Ok(t) => t,
            Err(
                ConvertError::Decode
                | ConvertError::Encode
                | ConvertError::Memory
                | ConvertError::ReadOnly
                | ConvertError::MissingComponent
                | ConvertError::UnsupportedCodec,
            ) => {
                rep.control().check()?;
                // Tek CPU denemesi; bileşen yoksa ilerleme sıfırlanmadan, dosya açılmadan biter.
                cpu_codec()?;
                rep.restart();
                attempt(None, TempFile::create(dir)?, rep)?
            }
            Err(e) => return Err(e),
        }
    } else {
        // GPU denenmiyor ya da yuva dolu ve bileşen var.
        cpu_codec()?;
        attempt(None, tmp, rep)?
    };
    let path = finished.commit(dir, stem, to)?;
    Ok((path, how.sound, subtitles.get()))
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
    let s = sound(p)?;
    let mut a = input.args(None);
    // Genel ve akış etiketleri yalnızca istenirse (ses dosyasının başlık, sanatçı, albüm … etiketleri
    // dahil); kapak resmi hiç taşınmaz. OGG etiketlerini dosyada değil akışında tutar.
    if input.keep_metadata && input.demuxer == "ogg" {
        a.extend(args([
            "-map_metadata:g".to_string(),
            format!("0:s:{}", s.index),
        ]));
    } else {
        a.extend(input.global_metadata());
    }
    if video_src {
        a.extend(drop_untitled_chapters(p, Format::M4a));
    }
    a.extend(map_stream(0, s, input.keep_metadata));
    if audio_copy_ok(Format::M4a, &s.codec) {
        a.extend(copy_all(0));
    } else {
        a.extend(encode_audio(0, Format::M4a, s));
    }
    let tmp = TempFile::create(dir)?;
    a.extend(tail(Format::M4a, &tmp, 0)?);
    let done = ffmpeg::run(
        bin,
        Job {
            args: a,
            stdout: Stdout::Progress,
            stdin: None,
            range: (0.05, 0.95),
            duration: p.duration,
            h264: None,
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
    let s = sound(p)?;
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
    a.extend(tail(Format::Flac, &flac, 0)?);
    let done = ffmpeg::run(
        bin,
        Job {
            args: a,
            stdout: Stdout::Progress,
            stdin: None,
            range: (0.05, 0.5),
            duration: p.duration,
            h264: None,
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
        gpu_waiting: ctl.gpu_waiting,
        dir_created: ctl.dir_created,
    };
    let out = crate::audio::convert(flac.path(), to, &inner, dir, stem, input.keep_metadata)?;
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
    // `fps` iki kare arasındaki boşluğu doldurur: duraklamış kayıtta dakikalarca, zamanı bozuk karede saatlerce.
    let steady = |fps: f64| format!("fps={fps},trim=end={GIF_MAX_SECONDS},");
    let mut chain = String::from(whole_frames(v));
    if v.fps.is_none_or(|f| f > GIF_MAX_FPS + 0.01) {
        chain.push_str(&steady(GIF_MAX_FPS));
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
        format!("{chain},{}format=bgra", steady(palette_fps(seconds))),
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
            h264: None,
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
            h264: None,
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
    a.extend(tail(Format::Gif, &tmp, 0)?);
    let done = ffmpeg::run(
        bin,
        Job {
            args: a,
            stdout: Stdout::Progress,
            stdin: Some(&pal.stdout),
            range: (0.3, 0.95),
            duration,
            h264: None,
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

    /// Bileşen varken kart dolu ya da kilit kullanılamaz ise iş beklemez, CPU'da yapılır (mevcut
    /// izinli geri dönüş). Ortam değişkenleri süreç geneli: test kendini ayrı süreçte çalıştırır.
    #[cfg(all(target_os = "linux", debug_assertions))]
    #[test]
    fn with_the_component_a_busy_card_falls_back_to_the_cpu_at_once() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        let me = "video::tests::with_the_component_a_busy_card_falls_back_to_the_cpu_at_once";
        if std::env::var_os("PF_MOCK_BUSY").is_none() {
            let runtime = tempfile::tempdir().unwrap();
            let bin = runtime.path().join("ffmpeg");
            fs::write(
                &bin,
                r#"#!/bin/sh
for arg do last=$arg; done
case " $* " in
  *" h264_nvenc "*) echo "kart dolu" >&2; exit 7 ;;
  *" libopenh264 "*) echo cpu > "${last#file:}"
    printf 'frame=25\nout_time_us=1000000\nprogress=end\n' ;;
  *) printf "Input #0, avi, from 'a':\n  Duration: 00:00:01.00, start: 0\n  Stream #0:0: Video: mpeg4, yuv420p, 320x240, 25 fps\n" >&2
    exit 1 ;;
esac
"#,
            )
            .unwrap();
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
            for dir in [runtime.path().to_path_buf(), runtime.path().join("yok")] {
                let ok = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", me, "--nocapture"])
                    .env("PF_MOCK_BUSY", "1")
                    .env("PF_FFMPEG", &bin)
                    .env("XDG_RUNTIME_DIR", dir)
                    .status()
                    .unwrap();
                assert!(ok.success());
            }
            return;
        }
        let _held = GpuSlot::try_take();
        let codec = H264Codec::for_test(b"deneme");
        let card = Gpu {
            api: gpu::GpuApi::Nvenc,
            device: None,
            name: "NVIDIA".into(),
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut ctl = Control::new(&cancel, &|_| {});
        ctl.gpu_started = &|| panic!("dolu kartta donanım denendi");
        ctl.gpu_waiting = &|| panic!("bileşen varken beklendi");
        for when_busy in [WhenBusy::Wait, WhenBusy::Report, WhenBusy::Defer] {
            let d = tempfile::tempdir().unwrap();
            let src = d.path().join("a.avi");
            fs::write(&src, "x").unwrap();
            let hw = Hw {
                mode: HwVideo::On,
                gpu: Some(&card),
                when_busy,
            };
            let out = convert(
                &src,
                Format::Avi,
                Format::Mp4,
                &ctl,
                d.path(),
                OsStr::new("a"),
                hw,
                false,
                Some(&codec),
            )
            .unwrap();
            assert_eq!(fs::read_to_string(&out.files[0]).unwrap(), "cpu\n");
        }
    }

    /// Otomatik modun kullandığı kare hızı kapsayıcının beyanıdır, ölçüm değildir (DSK-006). MKV
    /// başlığındaki `DefaultDuration` 60 fps diyorsa gerçek ortalaması 10 fps olan 1080p kaynak
    /// 1080p50 eşiğini geçer ve GPU'da denenir. MP4'te aynı akışın hızı örnek tablosundan
    /// hesaplandığı için ortalamadır ve eşiğin altında kalır. Bugünkü davranışı belgeler.
    #[test]
    fn auto_gpu_choice_follows_the_declared_frame_rate() {
        let bin = ffmpeg::locate().unwrap();
        let d = tempfile::tempdir().unwrap();
        let ffmpeg = |args: &[&str], out: &Path| {
            let ok = std::process::Command::new(&bin)
                .args(["-v", "error", "-y"])
                .args(args)
                .arg(out)
                .status()
                .unwrap();
            assert!(ok.success());
        };
        let (mkv, mp4) = (d.path().join("a.mkv"), d.path().join("a.mp4"));
        let vfr = "color=s=1920x1080:r=60:d=0.5,settb=1/1000,setpts=N*100";
        let keep = ["-fps_mode", "passthrough", "-enc_time_base:v", "1/1000"];
        let make = |out: &Path| {
            let mut a = vec!["-f", "lavfi", "-i", vfr, "-c:v", "mpeg4"];
            a.extend(keep);
            ffmpeg(&a, out);
        };
        make(&mkv);
        make(&mp4);
        let auto = |path: &Path| {
            let out = std::process::Command::new(&bin)
                .args(["-hide_banner", "-i"])
                .arg(path)
                .output()
                .unwrap();
            let p = probe::parse(&String::from_utf8_lossy(&out.stderr)).unwrap();
            let v = p.video().unwrap().clone();
            let gpu = gpu::wanted(HwVideo::Auto, Format::Mp4, &v);
            (v.fps.unwrap(), gpu)
        };
        assert_eq!(auto(&mkv), (60.0, true));
        let (fps, gpu) = auto(&mp4);
        assert!((9.5..10.5).contains(&fps), "{fps}");
        assert!(!gpu);
    }

    #[test]
    fn only_tiny_video_grows_and_only_where_the_encoder_needs_it() {
        for (w, h) in [(48, 48), (1920, 1080), (4097, 2160)] {
            assert_eq!(h264_grow(Some(w), Some(h)), 1);
        }
        assert_eq!(h264_grow(None, None), 1);
        let tiny = h264_grow(Some(192), Some(32));
        assert_eq!(tiny, if cfg!(windows) { 2 } else { 1 });
        assert_eq!(
            h264_grow(Some(16), Some(17)),
            if cfg!(windows) { 3 } else { 1 }
        );
    }

    /// Dizini başa almak bütün dosyayı bir kez daha yazar: film boyundaki çıktıda sonda kalır.
    #[test]
    fn a_long_film_is_not_written_twice() {
        let d = tempfile::tempdir().unwrap();
        let tmp = TempFile::create(d.path()).unwrap();
        let first = |to, size| {
            let a = tail(to, &tmp, size).unwrap();
            a.iter().any(|a| a == "+faststart")
        };
        const MB: u64 = 1 << 20;
        for to in [Format::Mp4, Format::Mov] {
            assert!(first(to, 200 * MB));
            assert!(!first(to, 300 * MB));
        }
        assert!(!first(Format::Mkv, MB));
        // Kopyada çıktı kaynak kadardır; kodlamada bit hızı ve süre de sayılır (700 MB'lık 4K film).
        let v = |w, h| (Some(w), Some(h), Some(24.0));
        assert_eq!(output_size(700 * MB, None, Some(7200.0)), 700 * MB);
        assert!(output_size(700 * MB, Some(v(3840, 2160)), Some(7200.0)) > 5000 * MB);
        assert_eq!(output_size(90 * MB, Some(v(640, 360)), Some(60.0)), 90 * MB);
        // Tarayıcının kaydettiği videoda süre yazmaz; çıktısı kaynağın katları olabilir.
        assert!(output_size(90 * MB, Some(v(640, 360)), None) > 900 * MB);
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
        // TV yayınının sesi.
        assert!(audio_copy_ok(Format::Mkv, "mp2") && !audio_copy_ok(Format::Mp4, "mp2"));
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
            id: None,
            kind: probe::Kind::Video,
            codec: "hevc".into(),
            attached_pic: false,
            default: true,
            language: None,
            width: Some(w),
            height: Some(h),
            fps: Some(50.0),
            channels: None,
            sample_fmt: None,
            color: Default::default(),
            dovi: None,
            interlaced: false,
            start: 0.0,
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
            id: None,
            kind: probe::Kind::Audio,
            codec: "ac3".into(),
            attached_pic: false,
            default: true,
            language: None,
            width: None,
            height: None,
            fps: None,
            channels: Some(6),
            sample_fmt: None,
            color: Default::default(),
            dovi: None,
            interlaced: false,
            start: 0.0,
        };
        let has_ac = |v: Vec<OsString>| v.iter().any(|x| x == "-ac:0");
        assert!(has_ac(encode_audio(0, Format::Mp4, &s)));
        assert!(has_ac(encode_audio(0, Format::Webm, &s)));
        assert!(!has_ac(encode_audio(0, Format::Avi, &s)));
    }
}
